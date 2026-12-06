//! The last lines of a session's screen, read back through `tail_lines`.
//!
//! These tests start real processes: the point of the crate is that escape sequences
//! and ioctls behave the way a real program expects, and a mock would test nothing.

use std::time::{Duration, Instant};

use ide_term::Session;

/// Waits until the program has finished and its whole output is on the screen.
///
/// The reader thread sets `is_alive` to false only after it has processed
/// everything the child wrote, so a finished child means a settled screen.
fn wait_for_exit(session: &Session) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && session.is_alive() {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!session.is_alive(), "the program never finished");
}

#[test]
fn the_last_lines_of_the_screen_are_read_back() {
    let session = Session::spawn(
        "sh",
        &[
            "-c".to_owned(),
            "printf \"a1\\na2\\na3\\na4\\na5\\n\"".to_owned(),
        ],
        80,
        24,
    )
    .expect("a session starts");
    wait_for_exit(&session);

    assert_eq!(
        session.tail_lines(2),
        "a4\na5",
        "the last two lines, trailing blanks cut: {:?}",
        session.contents()
    );
    assert_eq!(
        session.tail_lines(100),
        "a1\na2\na3\na4\na5",
        "more lines than there are clamps to everything: {:?}",
        session.contents()
    );
    assert_eq!(
        session.tail_lines(0),
        "",
        "zero lines is an empty answer: {:?}",
        session.contents()
    );
}
