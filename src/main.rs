use std::io::Write;
use std::process::ExitCode;

/// Lines on stderr, with the priorities the journal reads when it's what listens.
struct Log {
    journal: bool,
}

impl log::Log for Log {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.target().starts_with("prismbridge") && m.level() <= log::max_level()
    }

    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let priority = match r.level() {
            log::Level::Error => 3,
            log::Level::Warn => 4,
            log::Level::Info => 6,
            _ => 7,
        };
        let mark = if self.journal { format!("<{priority}>") } else { String::new() };
        let _ = writeln!(std::io::stderr(), "{mark}{}", r.args());
    }

    fn flush(&self) {}
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let _ = log::set_logger(Box::leak(Box::new(Log { journal: std::env::var_os("JOURNAL_STREAM").is_some() })));
    log::set_max_level(prismbridge::config::load().ok().and_then(|c| c.log).unwrap_or(log::LevelFilter::Info));
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("the system gives no event queue");
    match tokio::task::LocalSet::new().block_on(&runtime, prismbridge::cli::run(args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("prismbridge: {e:#}");
            ExitCode::FAILURE
        }
    }
}
