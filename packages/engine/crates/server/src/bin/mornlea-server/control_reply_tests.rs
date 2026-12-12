use super::ControlSocket;
use super::control::write_control_reply;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

/// Models a partial socket write that consumes the absolute deadline;
/// the control owner must stop before asking the socket to write again.
struct DeadlineConsumingSocket {
    deadline: Instant,
    writes: usize,
    flushes: usize,
}

impl Read for DeadlineConsumingSocket {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        unreachable!("reply test performs no reads")
    }
}

impl Write for DeadlineConsumingSocket {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.writes += 1;
        if self.writes == 1 {
            std::thread::sleep(
                self.deadline.saturating_duration_since(Instant::now()) + Duration::from_millis(1),
            );
        }
        Ok(bytes.len().min(1))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flushes += 1;
        Ok(())
    }
}

impl ControlSocket for DeadlineConsumingSocket {
    fn set_read_timeout(&self, _: Option<Duration>) -> io::Result<()> {
        Ok(())
    }

    fn set_write_timeout(&self, _: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn partial_reply_stops_when_absolute_deadline_expires() {
    let deadline = Instant::now() + Duration::from_millis(20);
    let mut socket = DeadlineConsumingSocket {
        deadline,
        writes: 0,
        flushes: 0,
    };
    write_control_reply(&mut socket, deadline, b"reply\n");
    assert_eq!(socket.writes, 1, "expired reply must not write again");
    assert_eq!(socket.flushes, 0, "expired reply must not flush");
}
