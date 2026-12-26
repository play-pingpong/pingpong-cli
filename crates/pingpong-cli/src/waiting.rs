use std::io::{IsTerminal, stderr};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

/// Does the work. When it takes a while, a terminal shows that it goes on, such as `⠹ Sending (3 s)`. The line is gone
/// afterwards, and pipes and CI never get it.
pub fn wait<T>(what: &(dyn Fn() -> String + Sync), work: impl FnOnce() -> T) -> T {
    if !stderr().is_terminal() {
        return work();
    }
    thread::scope(|scope| {
        let (work_goes_on, is_over) = channel::<()>();
        let show = move || {
            let start = Instant::now();
            let mut width = 0;
            // Most answers come sooner, and would only make it flicker
            let mut pause = Duration::from_millis(250);
            for mark in "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".chars().cycle() {
                if is_over.recv_timeout(pause) != Err(RecvTimeoutError::Timeout) {
                    break;
                }
                pause = Duration::from_millis(100);
                let seconds = match start.elapsed().as_secs() {
                    0 => String::new(),
                    seconds => format!(" ({seconds} s)"),
                };
                // Short enough for one line. Spaces instead of codes, because old Windows consoles would print those.
                let line = format!("{mark} {:.60}{seconds}", what());
                eprint!("\r{line:width$}");
                width = line.chars().count();
            }
            if width > 0 {
                eprint!("\r{:width$}\r", "");
            }
        };
        // Without a thread, there is only nothing to see
        let _ = thread::Builder::new().spawn_scoped(scope, show);
        let result = work();
        drop(work_goes_on);
        result
    })
}
