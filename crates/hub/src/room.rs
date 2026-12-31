// SPDX-License-Identifier: AGPL-3.0-only
//! Fits a chat into the model's context. A chat can grow longer than the model can read; then its oldest messages are
//! left out of what the model sees. The saved chat stays whole.
use serde_json::{Value, json};

/// What the model is sent, in this order.
pub struct Prompt<'a> {
    pub instructions: Option<&'a str>,
    /// The chat before the question.
    pub history: &'a [Value],
    /// The question, then the lookups made for it and what they found.
    pub turn: Vec<Value>,
}

/// Less of a lookup than this is no use.
const MIN_RESULT_CHARS: usize = 400;
const CUT: &str = "\n(The rest was left out: there is no room for it.)";

impl Prompt<'_> {
    fn messages(&self, start: usize) -> Value {
        let instructions = self
            .instructions
            .map(|text| json!({ "role": "system", "content": text }));
        instructions
            .into_iter()
            .chain(self.history[start..].iter().cloned())
            .chain(self.turn.iter().cloned())
            .collect()
    }

    /// The messages to send, in at most `room` tokens as `count` counts them. `start` is the first message of the
    /// history to send, and moves on when more has to go.
    ///
    /// It then moves further than it must. The engine reads only what's new since the last message, but everything if
    /// the beginning has changed, which takes seconds. So the beginning should change seldom.
    pub fn fit(
        &mut self,
        room: usize,
        start: &mut usize,
        count: impl Fn(&Value) -> Result<usize, String>,
    ) -> Result<Value, String> {
        *start = (*start).min(self.history.len());
        loop {
            let messages = self.messages(*start);
            if count(&messages)? <= room {
                return Ok(messages);
            }
            if *start < self.history.len() {
                *start = match self.first_that_fits(*start, room * 2 / 3, &count)? {
                    Some(s) => s,
                    None => self
                        .first_that_fits(*start, room, &count)?
                        .unwrap_or(self.history.len()),
                };
            } else if !self.shorten_a_result() {
                return Err("this message is too long for the model: send a shorter one".into());
            }
        }
    }

    /// The earliest later start that fits. Always at a message of the user's: a chat can't begin with an answer.
    fn first_that_fits(
        &self,
        start: usize,
        room: usize,
        count: &impl Fn(&Value) -> Result<usize, String>,
    ) -> Result<Option<usize>, String> {
        let mut starts: Vec<usize> = (start + 1..self.history.len())
            .filter(|i| self.history[*i]["role"] == "user")
            .collect();
        starts.push(self.history.len());
        // Fewer messages never take more room, so halving finds it.
        let (mut lo, mut hi) = (0, starts.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if count(&self.messages(starts[mid]))? <= room {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        Ok(starts.get(lo).copied())
    }

    /// Halve the longest lookup. False if none is worth it.
    fn shorten_a_result(&mut self) -> bool {
        let length = |m: &Value| m["content"].as_str().map_or(0, |t| t.chars().count());
        let longest = self
            .turn
            .iter_mut()
            .filter(|m| m["role"] == "tool")
            .max_by_key(|m| length(m));
        match longest {
            Some(m) if length(m) > MIN_RESULT_CHARS => {
                let text = m["content"].as_str().unwrap_or_default();
                let text = text.strip_suffix(CUT).unwrap_or(text);
                let half: String = text.chars().take(text.chars().count() / 2).collect();
                m["content"] = json!(half + CUT);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(role: &str, content: &str) -> Value {
        json!({ "role": role, "content": content })
    }

    /// A token for each character of text.
    fn count(messages: &Value) -> Result<usize, String> {
        let all = messages.as_array().unwrap().iter();
        Ok(all.map(|m| m["content"].as_str().unwrap().len()).sum())
    }

    fn chat(turns: usize) -> Vec<Value> {
        (0..turns)
            .flat_map(|_| [say("user", "0123456789"), say("assistant", "0123456789")])
            .collect()
    }

    #[test]
    fn the_oldest_messages_go_first_and_the_cut_stays_put() {
        let mut history = chat(5); // 100 tokens
        let mut start = 0;
        let mut sent = |history: &[Value], room| {
            let mut p = Prompt {
                instructions: Some("Be kind."),
                history,
                turn: vec![say("user", "And now?")],
            };
            let sent = p.fit(room, &mut start, count).unwrap();
            assert!(count(&sent).unwrap() <= room);
            (sent, start)
        };
        assert_eq!(sent(&history, 116).1, 0, "it just fits");
        let (messages, start) = sent(&history, 115);
        assert_eq!(start, 4, "down to two thirds");
        assert_eq!(messages[0]["role"], "system");
        assert_eq!(messages[1]["role"], "user");
        assert_eq!(messages[7]["content"], "And now?");
        history.extend(chat(1));
        assert_eq!(sent(&history, 115).1, 4, "still room for one more");
        history.extend(chat(1));
        assert_eq!(sent(&history, 115).1, 8);
    }

    #[test]
    fn long_lookups_are_cut_when_nothing_else_can_go() {
        let history = chat(3);
        let mut p = Prompt {
            instructions: None,
            history: &history,
            turn: vec![
                say("user", "What did I say?"),
                say("tool", &"é".repeat(4000)),
            ],
        };
        let mut start = 0;
        let sent = p.fit(1500, &mut start, count).unwrap();
        assert_eq!((start, sent.as_array().unwrap().len()), (6, 2));
        assert!(sent[1]["content"].as_str().unwrap().ends_with(CUT));

        let mut p = Prompt {
            instructions: None,
            history: &history,
            turn: vec![say("user", &"long ".repeat(500))],
        };
        assert!(p.fit(1500, &mut 0, count).unwrap_err().contains("too long"));
    }
}
