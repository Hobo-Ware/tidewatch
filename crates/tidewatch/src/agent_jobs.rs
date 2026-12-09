//! Providers and agent probing as background jobs: load or seed `profiles.toml`, look each CLI up on
//! `PATH` and ask it for its version, save edited providers. Each function starts one job and returns
//! at once; its `Done` arrives through `Jobs::drain`.

use std::ffi::OsString;

use tidewatch_core::agents::{find_on_path, probe_version_in};
use tidewatch_core::paths::TidewatchPaths;
use tidewatch_core::providers::Providers;

use crate::catalog::Availability;
use crate::jobs::Jobs;

pub(crate) enum Done {
    Loaded {
        providers: Providers,
    },
    Reloaded {
        providers: Providers,
    },
    Probed {
        agent: String,
        availability: Availability,
    },
    Saved {
        result: Result<(), String>,
        providers: Providers,
    },
    /// The Accounts page saved: only the account table is new, provider drafts stay as they are.
    AccountsSaved {
        result: Result<(), String>,
        providers: Providers,
    },
}

pub(crate) fn load(jobs: &Jobs<Done>, ctx: &egui::Context, paths: TidewatchPaths, path: OsString) {
    jobs.spawn(ctx, move || Done::Loaded {
        providers: Providers::load_or_seed(&paths, Some(&path)),
    });
}

pub(crate) fn reload(
    jobs: &Jobs<Done>,
    ctx: &egui::Context,
    paths: TidewatchPaths,
    path: OsString,
) {
    jobs.spawn(ctx, move || Done::Reloaded {
        providers: Providers::load_or_seed(&paths, Some(&path)),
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
    providers: Providers,
) {
    jobs.spawn(ctx, move || {
        let result = providers.save(&paths.profiles_file()).map_err(|e| e.to_string());
        Done::Saved { result, providers }
    });
}

/// [`save`] for the Accounts page: the saved providers with a changed account table.
pub(crate) fn save_accounts(
    jobs: &Jobs<Done>,
    ctx: &egui::Context,
    paths: TidewatchPaths,
    providers: Providers,
) {
    jobs.spawn(ctx, move || {
        let result = providers.save(&paths.profiles_file()).map_err(|e| e.to_string());
        Done::AccountsSaved { result, providers }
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
    fn first_launch_seeds_providers_for_the_agents_on_the_path_and_writes_the_file() {
        let home = tempfile::tempdir().unwrap();
        let bin = tempfile::tempdir().unwrap();
        fake_cli(bin.path(), "claude", "2.1.296");
        let paths = TidewatchPaths::new(home.path());
        let jobs = Jobs::new();
        load(&jobs, &egui::Context::default(), paths.clone(), bin.path().into());
        let Done::Loaded { providers } = next(&jobs) else { panic!("expected Loaded") };
        let ids: Vec<&str> = providers.provider.keys().map(String::as_str).collect();
        assert_eq!(ids, ["claude"]);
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
    fn saving_writes_profiles_toml_and_hands_the_providers_back() {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let providers = Providers::seeded(&["claude".to_owned()]);
        let jobs = Jobs::new();
        save(&jobs, &egui::Context::default(), paths.clone(), providers.clone());
        let Done::Saved { result, providers: back } = next(&jobs) else { panic!("expected Saved") };
        assert_eq!(result, Ok(()));
        assert_eq!(back, providers);
        assert_eq!(Providers::load(&paths.profiles_file()), providers);
    }
}
