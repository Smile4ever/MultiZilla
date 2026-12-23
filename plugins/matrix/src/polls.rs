//! Matrix polls (MSC3381, as Element sends them): a poll.start event with the question and
//! answers, poll.response events that refer to it (a person's latest response counts), and a
//! poll.end. Both the unstable names (org.matrix.msc3381.*) and the stable ones (m.poll.*)
//! are read; MultiZilla sends the unstable ones, which every client understands.

use serde_json::{json, Value};
use std::collections::HashMap;

pub const START: &str = "org.matrix.msc3381.poll.start";
pub const RESPONSE: &str = "org.matrix.msc3381.poll.response";
pub const END: &str = "org.matrix.msc3381.poll.end";
const TEXT: &str = "org.matrix.msc1767.text";

/// Every poll event type, for the history filter.
pub const TYPES: [&str; 6] = [START, RESPONSE, END, "m.poll.start", "m.poll.response", "m.poll.end"];

/// A poll as its start event has it.
#[derive(Clone, Debug, Default)]
pub struct Poll {
    pub question: String,
    /// (answer id, text)
    pub answers: Vec<(String, String)>,
    pub max: usize,
}

/// What a poll has received: each person's latest answers (with when), and whether it ended.
#[derive(Clone, Debug, Default)]
pub struct Tally {
    pub votes: HashMap<String, (i64, Vec<String>)>,
    pub closed: bool,
}

impl Tally {
    /// A response: counts when it is newer than what this person sent before.
    pub fn vote(&mut self, sender: &str, ts: i64, answers: Vec<String>) {
        if self.votes.get(sender).is_none_or(|(t, _)| *t <= ts) {
            self.votes.insert(sender.to_string(), (ts, answers));
        }
    }
}

/// Text in the forms MSC1767 allows: a plain string under the text key, `body`, or a list of
/// representations under `m.text`.
fn text_of(v: &Value) -> String {
    v[TEXT]
        .as_str()
        .or_else(|| v["body"].as_str())
        .or_else(|| v["m.text"].as_array().and_then(|l| l.iter().find_map(|t| t["body"].as_str())))
        .or_else(|| v.as_str())
        .unwrap_or("")
        .to_string()
}

/// The event's own block (`content[<type>]`), under either name.
fn block<'a>(ev: &'a Value, unstable: &str, stable: &str) -> Option<&'a Value> {
    match ev["type"].as_str()? {
        t if t == unstable => Some(&ev["content"][unstable]),
        t if t == stable => Some(&ev["content"][stable]),
        _ => None,
    }
}

/// The poll of a poll.start event.
pub fn start_of(ev: &Value) -> Option<Poll> {
    let p = block(ev, START, "m.poll.start")?;
    let answers: Vec<(String, String)> = p["answers"]
        .as_array()?
        .iter()
        .filter_map(|a| Some((a["id"].as_str()?.to_string(), text_of(a))))
        .collect();
    let max = p["max_selections"].as_u64().unwrap_or(1).max(1) as usize;
    Some(Poll { question: text_of(&p["question"]), answers, max })
}

/// The poll a response or end refers to.
fn target(ev: &Value) -> Option<String> {
    ev["content"]["m.relates_to"]["event_id"].as_str().map(String::from)
}

/// A poll.response: (the poll, the answers chosen; none takes the vote back).
pub fn response_of(ev: &Value) -> Option<(String, Vec<String>)> {
    let r = block(ev, RESPONSE, "m.poll.response")?;
    let answers = r["answers"].as_array().map(|l| l.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
    Some((target(ev)?, answers))
}

/// A poll.end: the poll it ends.
pub fn end_of(ev: &Value) -> Option<String> {
    block(ev, END, "m.poll.end")?;
    target(ev)
}

/// The poll in MultiZilla's form (docs/plugins/README.md, `poll`): votes per answer, only
/// answers the poll has and no more than it allows, as Element counts them.
pub fn shown(p: &Poll, t: &Tally, me: &str) -> Value {
    let mut count: HashMap<&str, i64> = HashMap::new();
    let mut voters = 0;
    for (_, answers) in t.votes.values() {
        let valid: Vec<&str> = answers.iter().map(String::as_str).filter(|a| p.answers.iter().any(|(id, _)| id == a)).take(p.max).collect();
        if valid.is_empty() {
            continue;
        }
        voters += 1;
        for a in valid {
            *count.entry(a).or_default() += 1;
        }
    }
    let mine: Vec<String> = t.votes.get(me).map(|(_, a)| a.clone()).unwrap_or_default();
    let options: Vec<Value> = p
        .answers
        .iter()
        .map(|(id, text)| {
            let votes = count.get(id.as_str()).copied().unwrap_or(0);
            let percent = if voters > 0 { votes * 100 / voters } else { 0 };
            json!({"id": id, "text": text, "votes": votes, "percent": percent, "chosen": mine.contains(id)})
        })
        .collect();
    json!({"question": p.question, "options": options, "total": voters, "multiple": p.max > 1, "anonymous": false, "closed": t.closed})
}

/// A new poll's content: the question, its answers ("a1", "a2", …), one choice or as many as
/// there are answers, and a plain-text fallback for clients without polls.
pub fn new(question: &str, answers: &[String], multiple: bool) -> Value {
    let list: Vec<Value> = answers.iter().enumerate().map(|(i, a)| json!({"id": format!("a{}", i + 1), TEXT: a})).collect();
    let fallback = std::iter::once(question.to_string()).chain(answers.iter().enumerate().map(|(i, a)| format!("{}. {a}", i + 1))).collect::<Vec<_>>().join("\n");
    json!({
        START: {"kind": "org.matrix.msc3381.poll.disclosed", "max_selections": if multiple { answers.len().max(1) } else { 1 },
            "question": {TEXT: question}, "answers": list},
        TEXT: fallback,
    })
}

/// A response to a poll (no answers: the vote taken back).
pub fn response(poll: &str, answers: &[String]) -> Value {
    json!({"m.relates_to": {"rel_type": "m.reference", "event_id": poll}, RESPONSE: {"answers": answers}})
}

/// The end of a poll.
pub fn end(poll: &str) -> Value {
    json!({"m.relates_to": {"rel_type": "m.reference", "event_id": poll}, END: {}, TEXT: "The poll has ended."})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn element_poll_counted() {
        let ev = json!({"type": START, "event_id": "$p", "content": {START: {"question": {TEXT: "Lunch?"}, "max_selections": 1,
            "answers": [{"id": "x", TEXT: "Pizza"}, {"id": "y", "m.text": [{"body": "Soup"}]}]}}});
        let p = start_of(&ev).expect("a poll");
        assert_eq!((p.question.as_str(), p.answers.len(), p.max), ("Lunch?", 2, 1));
        let mut t = Tally::default();
        let r = json!({"type": "m.poll.response", "content": {"m.relates_to": {"event_id": "$p"}, "m.poll.response": {"answers": ["x"]}}});
        let (poll, a) = response_of(&r).unwrap();
        assert_eq!(poll, "$p");
        t.vote("@ann:x", 10, a);
        t.vote("@me:x", 20, vec!["y".into()]);
        // an older response doesn't win over a newer one; an unknown answer doesn't count
        t.vote("@me:x", 5, vec!["x".into()]);
        t.vote("@bob:x", 30, vec!["nope".into()]);
        let v = shown(&p, &t, "@me:x");
        assert_eq!(v["total"], 2);
        assert_eq!((v["options"][0]["votes"].as_i64(), v["options"][1]["chosen"].as_bool()), (Some(1), Some(true)));
        assert_eq!(end_of(&json!({"type": END, "content": {"m.relates_to": {"event_id": "$p"}, END: {}}})).as_deref(), Some("$p"));
    }

    #[test]
    fn new_poll_reads_back() {
        let c = new("Q?", &["A".into(), "B".into()], true);
        let p = start_of(&json!({"type": START, "content": c})).unwrap();
        assert_eq!((p.answers[1].0.as_str(), p.max), ("a2", 2));
    }
}
