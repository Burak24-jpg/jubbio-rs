//! Audio playback in voice channels, over LiveKit.
//!
//! Join with [`GatewaySender::join_voice`](crate::GatewaySender::join_voice), then pass
//! the resulting [`Event::VoiceServerUpdate`](crate::Event::VoiceServerUpdate) to
//! [`VoiceConnection::connect`]. A later update for the same server replaces the
//! connection: connect again and drop the old one.
//!
//! [`Player`] adds a queue, pause, skip and volume on top of a connection.

use std::time::Duration;

use livekit::{
    options::{AudioEncoding, TrackPublishOptions},
    track::{LocalAudioTrack, LocalTrack, TrackSource},
    webrtc::{
        audio_frame::AudioFrame,
        audio_source::{native::NativeAudioSource, AudioSourceOptions, RtcAudioSource},
    },
    ConnectionState, Room, RoomOptions,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    time::{sleep, timeout},
};

pub use crate::player::{Player, PlayerEvent, Track};
use crate::{Error, Result, VoiceServer};

/// Sample rate of the audio passed to [`VoiceConnection::play_pcm`].
pub const SAMPLE_RATE: u32 = 48_000;
/// Interleaved channels of the audio passed to [`VoiceConnection::play_pcm`].
pub const CHANNELS: u32 = 2;

const SAMPLES_PER_FRAME: u32 = 960; // 20 ms
pub(crate) const FRAME_BYTES: usize = (SAMPLES_PER_FRAME * CHANNELS) as usize * 2;
const QUEUE_MS: u32 = 200;
/// Default bitrate limit of a Jubbio voice channel.
const BITRATE: u64 = 64_000;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// A connection to one voice channel. LiveKit reconnects by itself after short
/// interruptions.
pub struct VoiceConnection {
    room: Room,
    source: NativeAudioSource,
}

impl VoiceConnection {
    pub async fn connect(server: &VoiceServer) -> Result<Self> {
        let connecting = Room::connect(&server.endpoint, &server.token, RoomOptions::default());
        let (room, _) = timeout(CONNECT_TIMEOUT, connecting)
            .await
            .map_err(|_| Error::Voice("timed out while connecting to LiveKit".into()))?
            .map_err(voice_error)?;

        let source = NativeAudioSource::new(
            AudioSourceOptions::default(),
            SAMPLE_RATE,
            CHANNELS,
            QUEUE_MS,
        );
        let track =
            LocalAudioTrack::create_audio_track("music", RtcAudioSource::Native(source.clone()));
        let options = TrackPublishOptions {
            source: TrackSource::Microphone,
            audio_encoding: Some(AudioEncoding {
                max_bitrate: BITRATE,
            }),
            dtx: false,
            ..Default::default()
        };
        room.local_participant()
            .publish_track(LocalTrack::Audio(track), options)
            .await
            .map_err(voice_error)?;

        Ok(Self { room, source })
    }

    /// Plays 48 kHz stereo signed 16-bit little-endian PCM until the reader ends.
    ///
    /// Drop the future to stop early. Play one stream at a time.
    pub async fn play_pcm(&self, mut audio: impl AsyncRead + Unpin) -> Result<()> {
        while let Some(samples) = read_frame(&mut audio).await? {
            self.play_frame(samples).await?;
        }
        sleep(Duration::from_millis(QUEUE_MS.into())).await;
        Ok(())
    }

    /// Queues 20 ms of audio. Waits while the queue is full, which paces playback.
    pub(crate) async fn play_frame(&self, samples: Vec<i16>) -> Result<()> {
        if self.room.connection_state() == ConnectionState::Disconnected {
            return Err(Error::Voice("disconnected from LiveKit".into()));
        }
        let frame = AudioFrame {
            data: samples.into(),
            sample_rate: SAMPLE_RATE,
            num_channels: CHANNELS,
            samples_per_channel: SAMPLES_PER_FRAME,
        };
        self.source.capture_frame(&frame).await.map_err(voice_error)
    }

    /// Drops the audio that is queued but not played yet.
    pub(crate) fn clear_queue(&self) {
        self.source.clear_buffer();
    }

    /// The LiveKit room, for anything beyond playback.
    pub fn room(&self) -> &Room {
        &self.room
    }

    /// Closes the LiveKit connection. Also call `GatewaySender::leave_voice`.
    pub async fn close(self) -> Result<()> {
        self.room.close().await.map_err(voice_error)
    }
}

/// Reads 20 ms of audio, padding the last frame with silence.
pub(crate) async fn read_frame(audio: &mut (impl AsyncRead + Unpin)) -> Result<Option<Vec<i16>>> {
    let mut bytes = [0; FRAME_BYTES];
    let mut filled = 0;
    while filled < FRAME_BYTES {
        match audio.read(&mut bytes[filled..]).await {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) => return Err(voice_error(error)),
        }
    }
    // A trailing odd byte is not a sample.
    bytes[filled - filled % 2..].fill(0);
    Ok((filled > 0).then(|| {
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|sample| i16::from_le_bytes(*sample))
            .collect()
    }))
}

fn voice_error(error: impl std::fmt::Display) -> Error {
    Error::Voice(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn splits_audio_into_frames_and_pads_the_last_one() {
        let mut audio = vec![0; FRAME_BYTES];
        audio.extend([0x01, 0x02, 0xff]);
        let mut reader = audio.as_slice();
        let frame_len = (SAMPLES_PER_FRAME * CHANNELS) as usize;

        let first = read_frame(&mut reader).await.unwrap().unwrap();
        assert_eq!(first, vec![0; frame_len]);
        let last = read_frame(&mut reader).await.unwrap().unwrap();
        assert_eq!(last.len(), frame_len);
        assert_eq!(last[..2], [0x0201, 0]);
        assert!(read_frame(&mut reader).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn unreachable_server_is_an_error() {
        let server = VoiceServer {
            guild_id: "1".into(),
            endpoint: "ws://127.0.0.1:1".into(),
            token: "invalid".into(),
        };
        assert!(matches!(
            VoiceConnection::connect(&server).await,
            Err(Error::Voice(_))
        ));
    }
}
