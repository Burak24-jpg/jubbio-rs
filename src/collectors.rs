use tokio::sync::mpsc;

/// A thin wrapper around an async channel, handy for collecting messages or interactions.
pub struct Collector<T> {
    receiver: mpsc::Receiver<T>,
}

impl<T> Collector<T> {
    pub fn channel(capacity: usize) -> (mpsc::Sender<T>, Self) {
        let (sender, receiver) = mpsc::channel(capacity);
        (sender, Self { receiver })
    }

    pub async fn next(&mut self) -> Option<T> {
        self.receiver.recv().await
    }
}
