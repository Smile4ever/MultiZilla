//! Errors that say what could not be done: "Editing a message is not possible on IRC.",
//! never just "Not possible."
//!
//! Such an error travels as JSON, `{"text": "{action} is not possible on {net}.", "vars":
//! {"action": "edit", "net": "IRC"}}`: the interface translates the sentence, and puts in
//! the action's name from its own list (src/lib/actions.ts, `errText` in
//! src/lib/i18n.svelte.ts). Every other error stays plain text.

use serde_json::json;

/// "Editing a message is not possible on IRC." `action` is the method or `act` operation.
pub fn not_possible(net: &str, action: &str) -> String {
    json!({"text": tr!("{action} is not possible on {net}."), "vars": {"action": action, "net": net}}).to_string()
}

/// "The member list only works in a chat: open one first."
pub fn needs_chat(action: &str) -> String {
    json!({"text": tr!("{action} only works in a chat: open one first."), "vars": {"action": action}}).to_string()
}

/// "Nobody found for “smile4ever”." after a search for a person.
pub fn nobody_found(query: &str) -> String {
    json!({"text": tr!("Nobody found for “{text}”."), "vars": {"text": query.trim()}}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_what_is_not_possible() {
        let v: serde_json::Value = serde_json::from_str(&not_possible("IRC", "edit")).unwrap();
        assert_eq!(v["text"], "{action} is not possible on {net}.");
        assert_eq!((v["vars"]["action"].as_str(), v["vars"]["net"].as_str()), (Some("edit"), Some("IRC")));
        let v: serde_json::Value = serde_json::from_str(&needs_chat("members")).unwrap();
        assert_eq!(v["vars"]["action"], "members");
    }
}
