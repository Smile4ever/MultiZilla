//! Signal's polls: a message with a question and options (`pollCreate`); each vote is a
//! message of its own (`pollVote`) that replaces that person's earlier one, the one with the
//! higher vote count winning; the author ends it (`pollTerminate`). Votes are not anonymous.
//! Votes may be seen before their poll (history is read newest page first), so a poll's
//! entry starts with whatever comes first.

use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Default, Clone)]
pub struct Poll {
    pub question: String,
    pub options: Vec<String>,
    pub multiple: bool,
    pub closed: bool,
    /// voter -> (their vote count, the options they chose)
    pub votes: HashMap<String, (u32, Vec<u32>)>,
    /// the poll's message as last shown (for an update when a vote comes)
    pub msg: Option<Value>,
}

impl Poll {
    /// A vote; false when it is an older one than the voter's last.
    pub fn vote(&mut self, voter: &str, count: u32, options: Vec<u32>) -> bool {
        match self.votes.get(voter) {
            Some((c, _)) if *c >= count => false,
            _ => {
                self.votes.insert(voter.to_string(), (count, options));
                true
            }
        }
    }

    /// The count your next vote needs.
    pub fn next_count(&self, me: &str) -> u32 {
        self.votes.get(me).map(|(c, _)| c + 1).unwrap_or(1)
    }

    /// As MultiZilla shows a poll.
    pub fn to_json(&self, me: &str) -> Value {
        let voters = self.votes.values().filter(|(_, o)| !o.is_empty()).count() as i64;
        let options: Vec<Value> = self
            .options
            .iter()
            .enumerate()
            .map(|(i, text)| {
                let votes = self.votes.values().filter(|(_, o)| o.contains(&(i as u32))).count() as i64;
                let chosen = self.votes.get(me).is_some_and(|(_, o)| o.contains(&(i as u32)));
                let percent = if voters > 0 { votes * 100 / voters } else { 0 };
                json!({"id": i.to_string(), "text": text, "votes": votes, "percent": percent, "chosen": chosen})
            })
            .collect();
        json!({"question": self.question, "options": options, "total": voters, "multiple": self.multiple, "anonymous": false, "quiz": false, "closed": self.closed})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_vote_counts() {
        let mut p = Poll { question: "Lunch?".into(), options: vec!["pizza".into(), "soup".into()], ..Default::default() };
        assert!(p.vote("ann", 1, vec![0]));
        assert!(p.vote("bob", 1, vec![1]));
        // Ann changes her mind; an old copy of her first vote changes nothing
        assert!(p.vote("ann", 2, vec![1]));
        assert!(!p.vote("ann", 1, vec![0]));
        let v = p.to_json("ann");
        assert_eq!(v["total"], 2);
        assert_eq!(v["options"][0]["votes"], 0);
        assert_eq!(v["options"][1]["votes"], 2);
        assert_eq!(v["options"][1]["percent"], 100);
        assert_eq!(v["options"][1]["chosen"], true);
        assert_eq!(p.next_count("ann"), 3);
        // taken back: an empty vote
        assert!(p.vote("bob", 2, vec![]));
        assert_eq!(p.to_json("ann")["total"], 1);
    }
}
