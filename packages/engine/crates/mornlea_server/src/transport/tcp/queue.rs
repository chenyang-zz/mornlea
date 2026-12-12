use super::*;

/// One queued outbound envelope. The lane tag keeps the core acknowledgment
/// ledger exact: only frames taken from the core consume send acknowledgment
/// slots, while publication envelopes bypass that ledger entirely.
pub(super) enum Queued {
    Core(Vec<u8>),
    Outbox(Vec<u8>),
    Prepared(PreparedFrame),
}

impl Queued {
    pub(super) fn bytes(&self) -> &[u8] {
        match self {
            Queued::Core(frame) | Queued::Outbox(frame) => frame,
            Queued::Prepared(frame) => frame.as_bytes(),
        }
    }

    pub(super) fn is_core(&self) -> bool {
        matches!(self, Queued::Core(_))
    }
}

/// Keeps one ordered partial head while bounding both socket attempts and bytes.
/// WouldBlock defers the suffix; fatal errors leave retirement to the owner.
pub(super) fn drain_queue(
    writer: &mut impl Write,
    queue: &mut VecDeque<Queued>,
    head: &mut usize,
) -> DrainResult {
    let mut sent_core = 0;
    let mut bytes = 0;
    let mut fatal = None;
    for _ in 0..WRITE_ATTEMPT_BUDGET {
        if bytes == FLUSH_BYTE_BUDGET {
            break;
        }
        let Some(front) = queue.front() else {
            break;
        };
        let end = front.bytes().len().min(*head + FLUSH_BYTE_BUDGET - bytes);
        let written = match writer.write(&front.bytes()[*head..end]) {
            Ok(0) => {
                fatal = Some(io::ErrorKind::WriteZero.into());
                break;
            }
            Ok(written) => written,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                fatal = Some(error);
                break;
            }
        };
        bytes += written;
        *head += written;
        if *head == front.bytes().len() {
            if front.is_core() {
                sent_core += 1;
            }
            queue.pop_front();
            *head = 0;
        }
    }
    DrainResult { sent_core, fatal }
}
