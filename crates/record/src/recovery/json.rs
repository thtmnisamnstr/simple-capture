//! The `recovery` report's JSON.

use serde_json::{Value, json};

use super::{Outcome, RecoveryReport};

pub fn report_json(r: &RecoveryReport) -> Value {
    let outcome = match r.outcome {
        Outcome::Recovered => "recovered",
        Outcome::Damaged => "damaged",
        Outcome::AlreadyFinal => "already_final",
        Outcome::Locked => "locked",
        Outcome::NotAProject => "not_a_project",
    };
    json!({"dir": r.dir.to_string_lossy(), "outcome": outcome, "segments": r.segments,
           "dropped_segments": r.dropped_segments, "notes": r.notes})
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn the_report_has_its_event_shape() {
        let mut r = RecoveryReport {
            dir: PathBuf::from("/d"),
            outcome: Outcome::AlreadyFinal,
            segments: 2,
            dropped_segments: vec!["s1".into()],
            notes: vec!["n".into()],
        };
        assert_eq!(
            report_json(&r),
            json!({"dir":"/d","outcome":"already_final","segments":2,
                   "dropped_segments":["s1"],"notes":["n"]})
        );
        for (o, name) in [
            (Outcome::Recovered, "recovered"),
            (Outcome::Damaged, "damaged"),
            (Outcome::Locked, "locked"),
            (Outcome::NotAProject, "not_a_project"),
        ] {
            r.outcome = o;
            assert_eq!(report_json(&r)["outcome"], name);
        }
    }
}
