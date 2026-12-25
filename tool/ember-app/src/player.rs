//! Plays apps in the simulator of em-ui.

use std::time::Instant;

use em_lua::std_run::Options;
use em_lua::vm::End;
use em_ui::sim::to_png;
use em_ui::sim_app::card::Card;
use em_ui::sim_app::device::{Play, Step, play};

use ember_store::app::App;
use ember_store::files;

/// A picture kept after the last step: it is missing when not all steps were done. Steps come from
/// lines without control characters, so none of them has this name.
const LAST: &str = "\0last";

/// How a run went.
#[derive(Debug)]
pub struct Run {
    /// The pictures as PNGs, by name. The last one is `end`.
    pub shots: Vec<(String, Vec<u8>)>,
    /// The end of the app's output.
    pub log: String,
    /// The chats a message went to.
    pub sent: Vec<String>,
    /// What went wrong, if the app did not run until the steps were over or it had finished.
    pub problem: Option<String>,
}

/// Plays `app`. The simulator gets copies of the checked files in a folder of their own, so it never
/// opens anything else, and every run begins without saved data.
///
/// An app that does not stop within 2 seconds when it is told to ends this whole process: nothing can
/// end its thread from outside.
///
/// # Errors
///
/// The app does not open, or its copy cannot be written.
pub fn run(app: &App, mut steps: Vec<Step>) -> Result<Run, String> {
    let io = |e: std::io::Error| format!("a temporary folder: {e}");
    let temp = tempfile::tempdir().map_err(io)?;
    let folder = temp.path().join(&app.id);
    // No app can have this id, also where upper and lower case are the same.
    let data = temp.path().join(".data");
    std::fs::create_dir(&folder).map_err(io)?;
    std::fs::create_dir(&data).map_err(io)?;
    for (name, bytes) in app.files() {
        files::create(&folder.join(name), bytes).map_err(io)?;
    }
    steps.push(Step::Shot(LAST.into()));
    let card = Card::open(&folder, &data)?;
    let started = Instant::now();
    let mut played = play(card, steps, Play::default())?;
    let took = started.elapsed();
    let all = played.shots.len();
    played.shots.retain(|(name, _)| name != LAST);
    let complete = played.shots.len() < all;
    let problem = match played.end {
        End::Error(text) => Some(format!("the app ended with an error: {text}")),
        End::NoMemory => Some("the app ran out of memory".into()),
        // The simulator does not say that it was the time, so this looks at the clock.
        End::Stopped if !complete && took >= Options::default().limit => Some(format!(
            "the app was stopped after {} seconds of computing",
            Options::default().limit.as_secs()
        )),
        End::Stopped | End::Finished => None,
    };
    let shots = played.shots.iter();
    Ok(Run {
        shots: shots.map(|(n, p)| (n.clone(), to_png(p, 1))).collect(),
        log: played.log,
        sent: played.sent.into_iter().map(|(chat, _)| chat).collect(),
        problem,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{id, sample};

    fn play(lua: &str, steps: &[&str]) -> Run {
        let mut files = sample("T", "1.0", "");
        files[2].1 = lua.into();
        let steps = steps.iter().flat_map(|s| Step::parse(s).unwrap());
        run(&App::new(id("T"), files).unwrap(), steps.collect()).unwrap()
    }

    const PAGE: &str = "ui.page{items = {ui.label{text = \"x\"}}}\n";

    #[test]
    fn a_run_keeps_its_pictures() {
        let run = play(
            &format!("log('hi') {PAGE}"),
            &["shot 1", "wait 100", "shot 2"],
        );
        let names: Vec<_> = run.shots.iter().map(|s| s.0.as_str()).collect();
        assert_eq!((names, run.problem), (vec!["1", "2", "end"], None));
        assert!(run.log.contains("hi"));
        assert_eq!(ember_store::picture::check(&run.shots[0].1), Ok(()));
    }

    #[test]
    fn ends_are_told_apart() {
        let error = play(&format!("{PAGE} error('no')"), &["shot 1"]);
        assert!(error.problem.unwrap().contains("error"));
        let memory = play("local t = {} while true do t[#t + 1] = {} end", &["shot 1"]);
        assert!(memory.problem.unwrap().contains("memory"));
        assert_eq!(play(PAGE, &["hold", "shot 1"]).problem, None);
        assert_eq!(play("log(1)", &["shot 1"]).problem, None);
    }

    #[test]
    fn an_endless_app_is_reported() {
        let run = play("while true do end", &["shot 1"]);
        assert!(run.problem.unwrap().contains("10 seconds"));
    }
}
