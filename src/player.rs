use std::{
    collections::VecDeque,
    future::Future,
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use tokio::{
    io::AsyncRead,
    process::{Child, Command},
    sync::{mpsc, Notify},
};

use crate::{
    voice::{read_frame, VoiceConnection},
    Error, Result,
};

type Audio = Box<dyn AsyncRead + Send + Unpin>;

/// Something to play, with a title for the queue.
pub struct Track {
    title: String,
    source: Source,
}

enum Source {
    Ffmpeg(String),
    Pcm(Audio),
}

impl Track {
    /// An audio file, or anything else `ffmpeg` can open. Needs `ffmpeg` on the PATH.
    ///
    /// Don't pass text from users straight to this: `ffmpeg` also reads other files on
    /// your computer and addresses in your network.
    pub fn file(title: impl Into<String>, input: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            source: Source::Ffmpeg(input.into()),
        }
    }

    /// 48 kHz stereo signed 16-bit little-endian PCM.
    pub fn pcm(title: impl Into<String>, audio: impl AsyncRead + Send + Unpin + 'static) -> Self {
        Self {
            title: title.into(),
            source: Source::Pcm(Box::new(audio)),
        }
    }
}

/// What happened in a [`Player`]. The text is the track's title.
#[derive(Debug)]
pub enum PlayerEvent {
    Started(String),
    /// The track ended or was skipped.
    Finished(String),
    /// The track couldn't be played. The player goes on with the next one.
    Failed(String, Error),
    /// The voice connection is gone, and so is this player.
    Disconnected(Error),
}

/// Plays tracks one after another in a voice channel.
///
/// Playback runs in the background, so every method returns at once. Dropping the player
/// closes the voice connection; also call `GatewaySender::leave_voice` to leave.
pub struct Player {
    shared: Arc<Shared>,
}

impl Player {
    /// Takes over a voice connection. Must be called inside a Tokio runtime.
    pub fn new(voice: VoiceConnection) -> (Self, mpsc::UnboundedReceiver<PlayerEvent>) {
        let shared = Arc::new(Shared::default());
        let (events, receiver) = mpsc::unbounded_channel();
        let player = Self {
            shared: shared.clone(),
        };
        tokio::spawn(async move {
            let send = |samples| voice.play_frame(samples);
            run(&shared, &events, send, || voice.clear_queue()).await;
            let _ = voice.close().await;
        });
        (player, receiver)
    }

    /// Adds a track to the end of the queue. It starts right away if nothing is playing.
    pub fn add(&self, track: Track) {
        self.shared.change(|state| state.queue.push_back(track));
    }

    pub fn pause(&self) {
        self.shared.change(|state| state.paused = true);
    }

    pub fn resume(&self) {
        self.shared.change(|state| state.paused = false);
    }

    pub fn is_paused(&self) -> bool {
        self.shared.state().paused
    }

    /// Goes on with the next track and returns the title of the skipped one.
    pub fn skip(&self) -> Option<String> {
        self.shared.change(|state| {
            state.skip = true;
            state.current.clone()
        })
    }

    /// Stops playing and empties the queue.
    pub fn stop(&self) {
        self.shared.change(|state| {
            state.queue.clear();
            state.skip = true;
        });
    }

    /// 1.0 is the original volume, 0.0 is silent and 2.0 is the maximum.
    pub fn set_volume(&self, volume: f32) {
        self.shared
            .change(|state| state.volume = volume.clamp(0.0, 2.0));
    }

    pub fn volume(&self) -> f32 {
        self.shared.state().volume
    }

    pub fn now_playing(&self) -> Option<String> {
        self.shared.state().current.clone()
    }

    /// Titles of the waiting tracks, next one first.
    pub fn queue(&self) -> Vec<String> {
        let state = self.shared.state();
        state.queue.iter().map(|t| t.title.clone()).collect()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.change(|state| state.closed = true);
    }
}

struct State {
    queue: VecDeque<Track>,
    current: Option<String>,
    paused: bool,
    skip: bool,
    closed: bool,
    volume: f32,
}

struct Shared {
    state: Mutex<State>,
    changed: Notify,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                queue: VecDeque::new(),
                current: None,
                paused: false,
                skip: false,
                closed: false,
                volume: 1.0,
            }),
            changed: Notify::new(),
        }
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let result = change(&mut self.state());
        self.changed.notify_waiters();
        result
    }

    /// Waits until `check` returns something, trying again after every change.
    async fn wait_for<T>(&self, check: impl Fn(&mut State) -> Option<T>) -> T {
        loop {
            // Created before the check, so a change in between isn't missed.
            let changed = self.changed.notified();
            if let Some(value) = check(&mut self.state()) {
                return value;
            }
            changed.await;
        }
    }

    /// Waits for the next track; `None` once the player is closed.
    async fn next_track(&self) -> Option<Track> {
        self.wait_for(|state| {
            state.current = None;
            state.skip = false;
            if state.closed {
                return Some(None);
            }
            let track = state.queue.pop_front()?;
            state.current = Some(track.title.clone());
            Some(Some(track))
        })
        .await
    }

    async fn skipped(&self) {
        self.wait_for(|state| (state.skip || state.closed).then_some(()))
            .await
    }

    async fn resumed(&self) {
        self.wait_for(|state| (!state.paused).then_some(())).await
    }
}

enum PlayError {
    Track(Error),
    Connection(Error),
}

/// Plays the queue until the player is closed or `send` fails.
async fn run<Fut: Future<Output = Result<()>>>(
    shared: &Shared,
    events: &mpsc::UnboundedSender<PlayerEvent>,
    send: impl Fn(Vec<i16>) -> Fut,
    clear: impl Fn(),
) {
    while let Some(track) = shared.next_track().await {
        let title = track.title;
        let _ = events.send(PlayerEvent::Started(title.clone()));
        let event = match play(shared, track.source, &send, &clear).await {
            Ok(()) => PlayerEvent::Finished(title),
            Err(PlayError::Track(error)) => PlayerEvent::Failed(title, error),
            Err(PlayError::Connection(error)) => {
                let _ = events.send(PlayerEvent::Disconnected(error));
                shared.change(|state| {
                    state.queue.clear();
                    state.current = None;
                });
                return;
            }
        };
        let _ = events.send(event);
    }
}

async fn play<Fut: Future<Output = Result<()>>>(
    shared: &Shared,
    source: Source,
    send: impl Fn(Vec<i16>) -> Fut,
    clear: impl Fn(),
) -> std::result::Result<(), PlayError> {
    let (mut audio, mut ffmpeg) = match source {
        Source::Pcm(audio) => (audio, None),
        Source::Ffmpeg(input) => {
            let (audio, child) = start_ffmpeg(&input).map_err(PlayError::Track)?;
            (audio, Some(child))
        }
    };

    loop {
        let next = async {
            shared.resumed().await;
            read_frame(&mut audio).await
        };
        let samples = tokio::select! {
            biased;
            _ = shared.skipped() => {
                clear();
                return Ok(());
            }
            samples = next => samples.map_err(PlayError::Track)?,
        };
        let Some(mut samples) = samples else { break };
        let volume = shared.state().volume;
        if volume != 1.0 {
            for sample in &mut samples {
                // `as` stops at the loudest value instead of wrapping around.
                *sample = (f32::from(*sample) * volume) as i16;
            }
        }
        send(samples).await.map_err(PlayError::Connection)?;
    }

    if let Some(child) = &mut ffmpeg {
        let status = child.wait().await.map_err(ffmpeg_error)?;
        if !status.success() {
            return Err(ffmpeg_error(status));
        }
    }
    Ok(())
}

fn start_ffmpeg(input: &str) -> Result<(Audio, Child)> {
    let mut child = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-i", input])
        .args(["-vn", "-f", "s16le", "-ar", "48000", "-ac", "2", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| Error::Voice(format!("could not start ffmpeg: {error}")))?;
    let audio = child
        .stdout
        .take()
        .ok_or_else(|| Error::Voice("ffmpeg has no output".into()))?;
    Ok((Box::new(audio), child))
}

fn ffmpeg_error(error: impl std::fmt::Display) -> PlayError {
    PlayError::Track(Error::Voice(format!("ffmpeg failed: {error}")))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::{sleep, timeout};

    use super::*;
    use crate::voice::FRAME_BYTES;

    type Events = mpsc::UnboundedReceiver<PlayerEvent>;
    type Sound = mpsc::UnboundedReceiver<i16>;

    /// A player that reports the first sample of every frame instead of playing it.
    fn player() -> (Player, Events, Sound) {
        let shared = Arc::new(Shared::default());
        let player = Player {
            shared: shared.clone(),
        };
        let (events, event_receiver) = mpsc::unbounded_channel();
        let (sound, sound_receiver) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let send = |samples: Vec<i16>| {
                let result = sound.send(samples[0]);
                async move {
                    sleep(Duration::from_millis(1)).await;
                    result.map_err(|_| Error::Voice("gone".into()))
                }
            };
            run(&shared, &events, send, || {}).await;
        });
        (player, event_receiver, sound_receiver)
    }

    fn track(title: &str, sample: i16, frames: usize) -> Track {
        let audio = sample.to_le_bytes().repeat(FRAME_BYTES / 2 * frames);
        Track::pcm(title, std::io::Cursor::new(audio))
    }

    /// A track that never ends.
    fn endless(title: &str) -> Track {
        Track::pcm(title, tokio::io::repeat(1))
    }

    async fn next<T>(receiver: &mut mpsc::UnboundedReceiver<T>) -> Option<T> {
        timeout(Duration::from_secs(5), receiver.recv())
            .await
            .expect("nothing happened")
    }

    async fn expect(events: &mut Events, expected: &str) {
        let event = next(events).await.unwrap();
        assert!(format!("{event:?}").starts_with(expected), "{event:?}");
    }

    #[tokio::test]
    async fn plays_tracks_in_order() {
        let (player, mut events, mut sound) = player();
        player.add(track("a", 1, 2));
        player.add(track("b", 2, 1));
        for event in [r#"Started("a")"#, r#"Finished("a")"#] {
            expect(&mut events, event).await;
        }
        for event in [r#"Started("b")"#, r#"Finished("b")"#] {
            expect(&mut events, event).await;
        }
        for sample in [1, 1, 2] {
            assert_eq!(next(&mut sound).await, Some(sample));
        }
    }

    #[tokio::test]
    async fn skips_and_stops() {
        let (player, mut events, _sound) = player();
        assert_eq!(player.skip(), None);
        for title in ["a", "b", "c"] {
            player.add(endless(title));
        }
        expect(&mut events, r#"Started("a")"#).await;
        assert_eq!(player.queue(), ["b", "c"]);
        assert_eq!(player.skip().as_deref(), Some("a"));
        expect(&mut events, r#"Finished("a")"#).await;
        expect(&mut events, r#"Started("b")"#).await;
        assert_eq!(player.now_playing().as_deref(), Some("b"));

        player.stop();
        expect(&mut events, r#"Finished("b")"#).await;
        assert!(player.queue().is_empty());
        player.add(endless("d"));
        expect(&mut events, r#"Started("d")"#).await;
    }

    #[tokio::test]
    async fn pauses_and_resumes_and_skips_while_paused() {
        let (player, mut events, mut sound) = player();
        player.pause();
        player.add(track("a", 1, 1));
        player.add(endless("b"));
        expect(&mut events, "Started").await;
        sleep(Duration::from_millis(50)).await;
        assert!(sound.try_recv().is_err());

        player.resume();
        assert_eq!(next(&mut sound).await, Some(1));
        expect(&mut events, "Finished").await;
        expect(&mut events, r#"Started("b")"#).await;
        player.pause();
        player.skip();
        expect(&mut events, r#"Finished("b")"#).await;
    }

    #[tokio::test]
    async fn volume_changes_samples_without_wrapping_around() {
        let (player, _events, mut sound) = player();
        player.set_volume(0.5);
        player.add(track("quiet", 1000, 1));
        assert_eq!(next(&mut sound).await, Some(500));
        player.set_volume(9.0);
        assert_eq!(player.volume(), 2.0);
        player.add(track("loud", 30_000, 1));
        assert_eq!(next(&mut sound).await, Some(i16::MAX));
    }

    #[tokio::test]
    async fn dropping_the_player_and_losing_the_connection_end_playback() {
        let (dropped, mut events, _sound) = player();
        dropped.add(endless("a"));
        expect(&mut events, "Started").await;
        drop(dropped);
        expect(&mut events, "Finished").await;
        assert!(next(&mut events).await.is_none());

        let (lost, mut events, sound) = player();
        drop(sound);
        lost.add(endless("a"));
        expect(&mut events, "Started").await;
        expect(&mut events, "Disconnected").await;
        assert!(next(&mut events).await.is_none());
        assert_eq!(lost.now_playing(), None);
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_played_does_not_stop_the_queue() {
        // Fails the same way with and without ffmpeg installed.
        let (player, mut events, _sound) = player();
        player.add(Track::file("missing", "does-not-exist.mp3"));
        player.add(track("b", 1, 1));
        expect(&mut events, "Started").await;
        expect(&mut events, r#"Failed("missing""#).await;
        expect(&mut events, r#"Started("b")"#).await;
    }
}
