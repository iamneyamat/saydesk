//! Every sentence in phrase_list.txt must be understood exactly as
//! written there: `sentence => what SayDesk does`. A sentence the owner
//! reports as "not accepted" is added to that file with the right
//! answer, so it can never break again.
//!
//! After an intended change, run once with SAYDESK_WRITE_PHRASES=1 and
//! read the difference before keeping it.

use agent_core::phrases::{read, Reading};

fn show(sentence: &str) -> String {
    match read(sentence) {
        Reading::Run(steps) => steps
            .into_iter()
            .map(|s| format!("{} {}", s.command, serde_json::Value::Object(s.params)))
            .collect::<Vec<_>>()
            .join(" >> "),
        Reading::Ask(missing) => format!("ASK {}", missing.question()),
        Reading::Unknown => "AI".to_string(),
    }
}

#[test]
fn every_listed_sentence_is_understood() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/phrase_list.txt");
    let list = std::fs::read_to_string(path).unwrap();
    let mut wrong = Vec::new();
    let mut fresh = String::new();
    for line in list.lines() {
        let parts = line.split_once(" => ").filter(|_| !line.starts_with('#'));
        let Some((sentence, expected)) = parts else {
            fresh.push_str(line);
            fresh.push('\n');
            continue;
        };
        let got = show(sentence);
        fresh.push_str(&format!("{sentence} => {got}\n"));
        if got != expected.trim_end() {
            wrong.push(format!("{sentence}\n  expected {expected}\n  got      {got}"));
        }
    }
    if std::env::var_os("SAYDESK_WRITE_PHRASES").is_some() {
        std::fs::write(path, fresh).unwrap();
        return;
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}
