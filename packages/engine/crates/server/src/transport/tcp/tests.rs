use super::*;

enum Action {
    Bytes(usize),
    Error(io::ErrorKind),
}
#[derive(Default)]
struct Writer {
    actions: VecDeque<Action>,
    attempts: usize,
    written: usize,
}
impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.attempts += 1;
        match self.actions.pop_front() {
            Some(Action::Error(kind)) => Err(kind.into()),
            action => {
                let n = match action {
                    Some(Action::Bytes(n)) => n.min(bytes.len()),
                    _ => bytes.len(),
                };
                self.written += n;
                Ok(n)
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn drain_byte_budget_keeps_partial_head() {
    let mut writer = Writer::default();
    let mut queue = VecDeque::from([Queued::Core(vec![7; 2 << 20])]);
    let mut head = 0;
    let result = drain_queue(&mut writer, &mut queue, &mut head);
    assert_eq!(writer.written, 1 << 20);
    assert_eq!(head, 1 << 20);
    assert_eq!(queue.len(), 1);
    assert_eq!(result.sent_core, 0);
    assert!(result.fatal.is_none());
    let result = drain_queue(&mut writer, &mut queue, &mut head);
    assert_eq!(result.sent_core, 1);
    assert!(queue.is_empty());
    assert_eq!(head, 0);
}

#[test]
fn drain_interrupted_consumes_attempt_budget() {
    let mut writer = Writer {
        actions: (0..65)
            .map(|_| Action::Error(io::ErrorKind::Interrupted))
            .collect(),
        ..Default::default()
    };
    let mut queue = VecDeque::from([Queued::Core(vec![7])]);
    let mut head = 0;
    let result = drain_queue(&mut writer, &mut queue, &mut head);
    assert_eq!(writer.attempts, 64);
    assert_eq!(writer.written, 0);
    assert_eq!(queue.len(), 1);
    assert_eq!(head, 0);
    assert!(result.fatal.is_none());
}

#[test]
fn drain_broken_pipe_is_fatal() {
    let mut writer = Writer {
        actions: VecDeque::from([Action::Error(io::ErrorKind::BrokenPipe)]),
        ..Default::default()
    };
    let mut queue = VecDeque::from([Queued::Core(vec![7])]);
    let result = drain_queue(&mut writer, &mut queue, &mut 0);
    assert_eq!(result.fatal.unwrap().kind(), io::ErrorKind::BrokenPipe);
}

#[test]
fn drain_zero_write_is_fatal() {
    let mut writer = Writer {
        actions: VecDeque::from([Action::Bytes(0)]),
        ..Default::default()
    };
    let mut queue = VecDeque::from([Queued::Core(vec![7])]);
    let result = drain_queue(&mut writer, &mut queue, &mut 0);
    assert_eq!(result.fatal.unwrap().kind(), io::ErrorKind::WriteZero);
}

#[test]
fn drain_completed_core_survives_later_fatal() {
    let mut writer = Writer {
        actions: VecDeque::from([
            Action::Bytes(1),
            Action::Bytes(1),
            Action::Error(io::ErrorKind::BrokenPipe),
        ]),
        ..Default::default()
    };
    let mut queue = VecDeque::from([
        Queued::Core(vec![1]),
        Queued::Outbox(vec![2]),
        Queued::Core(vec![3]),
    ]);
    let result = drain_queue(&mut writer, &mut queue, &mut 0);
    assert_eq!(result.sent_core, 1);
    assert_eq!(result.fatal.unwrap().kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(queue.len(), 1);
}

#[test]
fn drain_would_block_keeps_partial_head() {
    let mut writer = Writer {
        actions: VecDeque::from([Action::Bytes(2), Action::Error(io::ErrorKind::WouldBlock)]),
        ..Default::default()
    };
    let mut queue = VecDeque::from([Queued::Core(vec![1; 4])]);
    let mut head = 0;
    let result = drain_queue(&mut writer, &mut queue, &mut head);
    assert_eq!(result.sent_core, 0);
    assert!(result.fatal.is_none());
    assert_eq!(head, 2);
    assert_eq!(writer.attempts, 2);
}
