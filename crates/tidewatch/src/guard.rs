//! `tidewatch --guard ledger [--stop]`: the progress-report hook of an agent tab. It runs before any
//! window code and ends the process. Any other word is a hook an older version wrote into a tab's
//! settings: it does nothing, so a resumed agent is never blocked by it.

use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;

use tidewatch_core::guard_ledger;

pub(crate) const FLAG: &str = "--guard";
const LEDGER: &str = "ledger";
const STOP: &str = "--stop";

pub(crate) fn run(args: &[OsString]) -> i32 {
    if args.first().is_some_and(|word| word == LEDGER) {
        return ledger(args.get(1).is_some_and(|word| word == STOP));
    }
    0
}

/// The start of a turn is noted, and at the end of one an agent that left no report is asked for it
/// with exit 2. Outside an agent tab's environment, or on any trouble reading, it does nothing.
fn ledger(stop: bool) -> i32 {
    let tab = std::env::var_os(guard_ledger::TAB_ENV).map(PathBuf::from);
    let mut payload = String::new();
    if std::io::stdin().read_to_string(&mut payload).is_err() {
        return 0;
    }
    guard_ledger::run(stop, &payload, tab.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hook_word_an_older_version_wrote_does_nothing() {
        for word in ["comments", "trailers", "git", "gh"] {
            assert_eq!(run(&[OsString::from(word)]), 0, "{word}");
        }
        assert_eq!(run(&[]), 0);
    }
}
