//! What the camera driver does once a stream of its has closed (docs/CAMERA.md "A driver serves one stream"), pure so the host tests it.
//! A driver process serves one stream in its life: its frame thread ends with the stream, and the front end is closed only by the kernel's switch off, which powers the module down (kernel camera_power.rs: without Linux's close replayed, the next open's front end takes no frames, 2026-10-21).
//! So the next open needs a fresh driver, and a ranging session cannot keep a driver that has closed a stream: while it did (2026-12-03 to 2026-12-09), every later open in that driver's life was answered 4.

/// The driver's next step after a CLOSE, or after its holder's process ended.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum After {
    /// Spawned by hand to stay (a bench's sweep): it stays, closed, and answers every later open 4, so the sweep's next open never falls thru to the vault's driver.
    StaysClosed,
    /// No stream was open and a ranging session lives: the driver stays for the session, and can still open a camera.
    Waits,
    /// It ends; the kernel starts a fresh driver at the next call.
    Ends,
    /// A stream closed beside a ranging session: the session is stopped (its held reads answered "no session"), then the driver ends; the session's clients open again on the fresh driver (its generation 0 answers theirs `[6]`).
    EndsWithSession,
}

/// `stay`: spawned by hand to stay; `streamed`: a stream was open and has just closed; `session`: a ranging session lives.
pub fn after_close(stay: bool, streamed: bool, session: bool) -> After {
    match (stay, streamed, session) {
        (true, _, _) => After::StaysClosed,
        (false, false, true) => After::Waits,
        (false, false, false) => After::Ends,
        (false, true, true) => After::EndsWithSession,
        (false, true, false) => After::Ends,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_spawned_driver_stays_closed_whatever_else() {
        for streamed in [false, true] {
            for session in [false, true] {
                assert_eq!(after_close(true, streamed, session), After::StaysClosed);
            }
        }
    }

    #[test]
    fn a_stream_closed_beside_a_session_ends_the_driver() {
        // The fault of 2026-12-09: this case stayed for the session and refused every later open.
        assert_eq!(after_close(false, true, true), After::EndsWithSession);
        assert_eq!(after_close(false, true, false), After::Ends);
    }

    #[test]
    fn a_close_with_nothing_open_leaves_a_session_ranging() {
        assert_eq!(after_close(false, false, true), After::Waits);
        assert_eq!(after_close(false, false, false), After::Ends);
    }

    #[test]
    fn only_a_hand_spawned_driver_is_ever_left_closed() {
        // A driver left alive after a close must be one that can still open: the kernel's driver never stays closed.
        for streamed in [false, true] {
            for session in [false, true] {
                assert_ne!(after_close(false, streamed, session), After::StaysClosed);
            }
        }
    }
}
