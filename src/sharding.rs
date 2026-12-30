#[derive(Debug, Clone)]
pub struct ShardConfig {
    pub shard_id: u32,
    pub shard_count: u32,
}

impl ShardConfig {
    pub fn new(shard_id: u32, shard_count: u32) -> Option<Self> {
        if shard_count == 0 || shard_id >= shard_count {
            return None;
        }
        Some(Self {
            shard_id,
            shard_count,
        })
    }
}

/// Plans which shards to run. Starting the processes and passing messages between them is up to your app.
#[derive(Debug, Clone)]
pub struct ShardPlan {
    pub shards: Vec<ShardConfig>,
}

impl ShardPlan {
    pub fn all(count: u32) -> Self {
        let shards = (0..count)
            .filter_map(|id| ShardConfig::new(id, count))
            .collect();
        Self { shards }
    }
}
