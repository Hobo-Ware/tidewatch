//! Providers and agent probing as background jobs: load or seed `profiles.toml`, look each CLI up on
//! `PATH` and ask it for its version, save edited profiles. Each function starts one job and returns
//! at once; its `Done` arrives through `Jobs::drain`.

use std::ffi::OsString;

use tidewatch_core::agents::{find_on_path, probe_version_in};
use tidewatch_core::paths::TidewatchPaths;
use tidewatch_core::providers::Providers;

use crate::catalog::Availability;
use crate::jobs::Jobs;

pub(crate) enum Done {
    Loaded {
        profiles: Providers,
    },
    Reloaded {
        profiles: Providers,
    },
    Probed {
        agent: String,
        availability: Availability,
    },
    Saved {
        result: Result<(), String>,
        profiles: Providers,
    },
    /// The Accounts page saved: only the account table is new, profile drafts stay as they are.
    AccountsSaved {
        result: Result<(), String>,
        profiles: Providers,
    },
}

pub(crate) fn load(jobs: &Jobs<Done>, ctx: &egui::Context, paths: TidewatchPaths, path: OsString) {
    jobs.spawn(ctx, move || Done::Loaded {
        profiles: Providers::load_or_seed(&paths, Some(&path)),
    });
}

pub(crate) fn reload(
    jobs: &Jobs<Done>,
    ctx: &egui::Context,
    paths: TidewatchPaths,
    path: OsString,
) {
    jobs.spawn(ctx, move || Done::Reloaded {
        profiles: Providers::load_or_seed(&paths, Some(&path)),
    });
}

pub(crate) fn probe(
    jobs: &Jobs<Done>,
    ctx: &egui::Context,
    agent: String,
    bin: String,
    path: OsString,
) {
    jobs.spawn(ctx, move || {
        let availability = availability_of(&bin, &path);
        Done::Probed { agent, availability }
    });
}

pub(crate) fn save(
    jobs: &Jobs<Done>,
    ctx: &egui::Context,
    paths: TidewatchPaths,
    profiles: Providers,
) {
    jobs.spawn(ctx, move || {
        let result = profiles.save(&paths.profiles_file()).map_err(|e| e.to_string());
        Done::Saved { result, profiles }
    });
}

/// [`save`] for the Accounts page: the saved profiles with a changed account table.
pub(crate) fn save_accounts(
    jobs: &Jobs<Done>,
    ctx: &egui::Context,
    paths: TidewatchPaths,
    profiles: Providers,
) {
    jobs.spawn(ctx, move || {
        let result = profiles.save(&paths.profiles_file()).map_err(|e| e.to_string());
        Done::AccountsSaved { result, profiles }
    });
}

fn availability_of(bin: &str, path: &OsString) -> Availability {
    match find_on_path(bin, Some(path)) {
        None => Availability::Missing,
        Some(_) => Availability::Found(probe_version_in(bin, Some(path))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_exec::write_executable_from_a_child;
    use std::time::{Duration, Instant};

    fn next(jobs: &Jobs<Done>) -> Done {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(done) = jobs.drain().into_iter().next() {
                return done;
            }
            assert!(Instant::now() < deadline, "the job never finished");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn fake_cli(dir: &std::path::Path, name: &str, version: &str) {
        write_executable_from_a_child(
            &dir.join(name),
            &format!("#!/bin/sh\necho '{name} {version}'\n"),
        );
    }

    #[test]
    fn first_launch_seeds_profiles_for_the_agents_on_the_path_and_writes_the_file() {
        let home = tempfile::tempdir().unwrap();
        let bin = tempfile::tempdir().unwrap();
        fake_cli(bin.path(), "claude", "2.1.296");
        let paths = TidewatchPaths::new(home.path());
        let jobs = Jobs::new();
        load(&jobs, &egui::Context::default(), paths.clone(), bin.path().into());
        let Done::Loaded { profiles } = next(&jobs) else { panic!("expected Loaded") };
        let ids: Vec<&str> = profiles.profile.keys().map(String::as_str).collect();
        assert_eq!(ids, ["builder", "reviewer"]);
        assert!(paths.profiles_file().is_file());
        assert!(!paths.config_dir().join("workflows.toml").exists());
    }

    #[test]
    fn a_probe_reports_the_version_or_that_the_cli_is_missing() {
        let bin = tempfile::tempdir().unwrap();
        fake_cli(bin.path(), "fakeagent", "9.8.7");
        let jobs = Jobs::new();
        let ctx = egui::Context::default();
        probe(&jobs, &ctx, "fake".into(), "fakeagent".into(), bin.path().into());
        let Done::Probed { agent, availability } = next(&jobs) else { panic!("expected Probed") };
        assert_eq!(
            (agent.as_str(), availability),
            ("fake", Availability::Found(Some("9.8.7".into())))
        );
        probe(&jobs, &ctx, "gone".into(), "no-such-cli".into(), bin.path().into());
        let Done::Probed { availability, .. } = next(&jobs) else { panic!("expected Probed") };
        assert_eq!(availability, Availability::Missing);
    }

    #[test]
    fn saving_writes_profiles_toml_and_hands_the_profiles_back() {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let profiles = Providers::seeded(&["claude".to_owned()]);
        let jobs = Jobs::new();
        save(&jobs, &egui::Context::default(), paths.clone(), profiles.clone());
        let Done::Saved { result, profiles: back } = next(&jobs) else { panic!("expected Saved") };
        assert_eq!(result, Ok(()));
        assert_eq!(back, profiles);
        assert_eq!(Providers::load(&paths.profiles_file()), profiles);
    }
}
