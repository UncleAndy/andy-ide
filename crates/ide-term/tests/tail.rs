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

#[test]
fn the_scrollback_is_read_beside_the_screen() {
    let session = Session::spawn(
        "sh",
        &[
            "-c".to_owned(),
            "i=1; while [ $i -le 40 ]; do printf 'a%s\\n' \"$i\"; i=$((i+1)); done".to_owned(),
        ],
        80,
        24,
    )
    .expect("a session starts");
    wait_for_exit(&session);

    let expected: Vec<String> = (1..=40).map(|i| format!("a{i}")).collect();
    assert_eq!(
        session.tail_lines(30),
        expected[10..].join("\n"),
        "the last 30 of 40 lines, scrollback included: {:?}",
        session.contents()
    );
    assert_eq!(
        session.tail_lines(100),
        expected.join("\n"),
        "more lines than there are clamps to everything: {:?}",
        session.contents()
    );
}

#[test]
fn the_scrollback_is_walked_in_screenfuls() {
    let session = Session::spawn(
        "sh",
        &[
            "-c".to_owned(),
            "i=1; while [ $i -le 100 ]; do printf 'a%s\\n' \"$i\"; i=$((i+1)); done".to_owned(),
        ],
        80,
        24,
    )
    .expect("a session starts");
    wait_for_exit(&session);

    let expected: Vec<String> = (1..=100).map(|i| format!("a{i}")).collect();
    assert_eq!(
        session.tail_lines(30),
        expected[70..].join("\n"),
        "the last 30 of 100 lines, the scrollback walked in screenfuls: {:?}",
        session.contents()
    );
    assert_eq!(
        session.tail_lines(100),
        expected.join("\n"),
        "more lines than there are clamps to everything: {:?}",
        session.contents()
    );
}
