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

/// Waits until the screen holds `needle`, or gives up.
fn wait_for(session: &Session, needle: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if session.contents().contains(needle) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Waits until the screen holds `needle` and then stops changing.
///
/// A command's answer is not complete when its last line appears: the shell
/// still has to draw the next prompt. The mark for the next command is taken
/// from the scrollback at the moment its `\n` is written, so the test must not
/// write it until the previous command has fully settled.
fn wait_for_settled(session: &Session, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last = String::new();
    let mut stable = 0;
    while Instant::now() < deadline {
        let now = session.contents();
        if !now.contains(needle) {
            stable = 0;
        } else if now == last {
            stable += 1;
            if stable >= 5 {
                return;
            }
        } else {
            stable = 0;
        }
        last = now;
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("never settled with {needle}: {:?}", session.contents());
}

/// An interactive shell with a prompt of its own: a leading newline (so the
/// screen scrolls between commands) and a plain `$ `, independent of the
/// machine's PS1.
fn shell_with_prompt(cols: u16, rows: u16) -> Session {
    Session::spawn(
        "bash",
        &["-c".to_owned(), "PS1='\\n$ ' exec bash --norc".to_owned()],
        cols,
        rows,
    )
    .expect("a session starts")
}

#[test]
fn the_tail_starts_at_the_nth_last_entered_command() {
    let mut session = shell_with_prompt(80, 3);
    assert!(
        wait_for(&session, "$"),
        "no prompt: {:?}",
        session.contents()
    );

    session
        .write(b"echo one\n")
        .expect("the write goes through");
    wait_for_settled(&session, "one");
    session
        .write(b"echo two\n")
        .expect("the write goes through");
    wait_for_settled(&session, "two");

    let one = session.tail_calls(1);
    assert!(
        one.contains("echo two"),
        "the last command is missing: {one:?}"
    );
    assert!(
        one.lines().any(|line| line.trim_end() == "two"),
        "the last command's output is missing: {one:?}"
    );
    assert!(
        !one.contains("echo one"),
        "the first command leaked into the last call: {one:?}"
    );

    let both = session.tail_calls(2);
    assert!(
        both.contains("echo one") && both.contains("echo two"),
        "the two commands are not both there: {both:?}"
    );

    assert_eq!(session.tail_calls(0), "", "zero calls is an empty answer");

    let all = session.tail_calls(100);
    assert!(
        all.contains("echo one") && all.contains("echo two"),
        "more calls than there are clamps to the oldest mark: {all:?}"
    );
    session.kill();
}

#[test]
fn nothing_entered_means_an_empty_tail() {
    let mut session = shell_with_prompt(80, 3);
    assert!(
        wait_for(&session, "$"),
        "no prompt: {:?}",
        session.contents()
    );
    assert_eq!(session.tail_calls(1), "", "no input, no tail");
    session.kill();
}
