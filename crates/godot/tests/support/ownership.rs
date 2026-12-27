use crate::abi::boundary::{self, BoundaryValue, CoreOpenSpec, CoreTokenValue};
use crate::rust_core::CoreArena;
use ::client::contracts::{ClientEndpoint, ClientError};

pub(crate) trait CoreConsumer {
    fn apply(&mut self, _frame: &BoundaryValue) {}
    fn invalidate(&mut self) {}
    fn release(&mut self) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ConsumerHandle {
    slot: u32,
    generation: u64,
}

struct ConsumerEntry {
    handle: ConsumerHandle,
    consumer: Box<dyn CoreConsumer>,
}

pub(crate) struct CoreOwnership {
    arena: CoreArena,
    token: Option<CoreTokenValue>,
    epoch: String,
    retained_frame: Option<BoundaryValue>,
    consumers: Vec<ConsumerEntry>,
    next_slot: u32,
}

impl CoreOwnership {
    pub(crate) fn new(arena: CoreArena) -> Self {
        Self {
            arena,
            token: None,
            epoch: String::new(),
            retained_frame: None,
            consumers: Vec::new(),
            next_slot: 0,
        }
    }

    pub(crate) fn open_with_endpoint(
        &mut self,
        spec: &CoreOpenSpec,
        endpoint: Box<dyn ClientEndpoint>,
    ) -> Result<CoreTokenValue, ClientError> {
        let token = self.arena.open_with_endpoint(spec, endpoint)?;
        self.token = Some(token);
        Ok(token)
    }

    pub(crate) fn connect(
        &mut self,
        endpoint: &BoundaryValue,
        identity: &BoundaryValue,
    ) -> BoundaryValue {
        let Some(token) = self.token else {
            return boundary::outcome(Err(ClientError::InvalidState));
        };
        let answer = self
            .arena
            .connect_routine(&token.to_boundary(), endpoint, identity);
        if let Some(text) = success_text(&answer) {
            self.epoch = text;
        }
        answer
    }

    pub(crate) fn submit_input(
        &mut self,
        token: &BoundaryValue,
        epoch: &BoundaryValue,
        batch: &BoundaryValue,
    ) -> BoundaryValue {
        self.arena.submit_routine(token, epoch, batch)
    }

    pub(crate) fn tick(&mut self, work: &BoundaryValue) -> bool {
        let Some(token) = self.token else {
            return false;
        };
        if self.epoch.is_empty() {
            return false;
        }
        let epoch = BoundaryValue::Text(self.epoch.clone());
        let stepped = self.arena.step_routine(&token.to_boundary(), &epoch, work);
        if !is_success(&stepped) {
            return true;
        }
        let pulled = self.arena.pull_frame_routine(&token.to_boundary(), &epoch);
        let Some(frame) = success_value(&pulled) else {
            return true;
        };
        self.retained_frame = Some(frame.clone());
        for entry in &mut self.consumers {
            entry.consumer.apply(&frame);
        }
        true
    }

    pub(crate) fn reset(&mut self) -> BoundaryValue {
        let Some(token) = self.token else {
            return boundary::outcome(Err(ClientError::InvalidState));
        };
        if self.epoch.is_empty() {
            return boundary::outcome(Err(ClientError::InvalidState));
        }
        let epoch = BoundaryValue::Text(self.epoch.clone());
        let answer = self.arena.reset_routine(&token.to_boundary(), &epoch);
        if let Some(fresh) = success_text(&answer) {
            self.epoch = fresh;
            self.retained_frame = None;
            for entry in &mut self.consumers {
                entry.consumer.invalidate();
            }
        }
        answer
    }

    pub(crate) fn close(&mut self) -> BoundaryValue {
        for mut entry in self.consumers.drain(..).rev() {
            entry.consumer.release();
        }
        let answer = match self.token.take() {
            Some(token) => self.arena.close_routine(&token.to_boundary()),
            None => boundary::outcome(Ok(BoundaryValue::Null)),
        };
        self.epoch.clear();
        self.retained_frame = None;
        answer
    }

    pub(crate) fn register_consumer(
        &mut self,
        consumer: Box<dyn CoreConsumer>,
    ) -> Option<ConsumerHandle> {
        let token = self.token?;
        self.next_slot += 1;
        let handle = ConsumerHandle {
            slot: self.next_slot,
            generation: token.generation(),
        };
        self.consumers.push(ConsumerEntry { handle, consumer });
        Some(handle)
    }

    pub(crate) fn retained_consumers(&self) -> usize {
        self.consumers.len()
    }

    pub(crate) fn is_registered(&self, handle: ConsumerHandle) -> bool {
        self.consumers.iter().any(|entry| entry.handle == handle)
    }

    pub(crate) fn epoch(&self) -> &str {
        &self.epoch
    }

    pub(crate) fn retained_frame(&self) -> Option<&BoundaryValue> {
        self.retained_frame.as_ref()
    }

    pub(crate) fn visible_frame(&self) -> Option<&BoundaryValue> {
        let token = self.token?;
        self.arena.visible_frame(token).ok()
    }

    pub(crate) fn releases(&self) -> usize {
        self.arena.releases()
    }
}

fn is_success(answer: &BoundaryValue) -> bool {
    answer.field("ok").and_then(|flag| flag.as_bool().ok()) == Some(true)
}

fn success_value(answer: &BoundaryValue) -> Option<BoundaryValue> {
    if is_success(answer) {
        answer.field("value").cloned()
    } else {
        None
    }
}

fn success_text(answer: &BoundaryValue) -> Option<String> {
    if is_success(answer) {
        answer.field("value")?.as_text().ok().map(str::to_string)
    } else {
        None
    }
}
