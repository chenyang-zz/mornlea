use super::*;

impl LifecycleRecord {
    pub fn try_new(
        header: RecordHeader,
        transition: LifecycleTransition,
        generation: u64,
        resource_order: Vec<ResourceKey>,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            header,
            transition,
            generation,
            resource_order,
        })
    }

    pub fn header(&self) -> &RecordHeader {
        &self.header
    }

    pub fn transition(&self) -> LifecycleTransition {
        self.transition
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn resource_order(&self) -> &[ResourceKey] {
        &self.resource_order
    }
}

impl DiagnosticRecord {
    pub fn try_new(
        header: RecordHeader,
        producer: ProducerIdentity,
        frame_index: u64,
        queue_high_water: QueueCounters,
        rejected: ErrorClassCounters,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            header,
            producer,
            frame_index,
            queue_high_water,
            rejected,
        })
    }

    pub fn header(&self) -> &RecordHeader {
        &self.header
    }

    pub fn producer(&self) -> &ProducerIdentity {
        &self.producer
    }

    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }

    pub fn queue_high_water(&self) -> &QueueCounters {
        &self.queue_high_water
    }

    pub fn rejected(&self) -> &ErrorClassCounters {
        &self.rejected
    }
}
