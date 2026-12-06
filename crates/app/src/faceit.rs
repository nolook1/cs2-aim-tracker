//! Reads your recent matches from the FACEIT Data API (free key from
//! developers.faceit.com). Downloading demos needs FACEIT's separate,
//! application-only Downloads API, so the app links to the match room instead
//! and picks the demo up from your Downloads folder.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

const API: &str = "https://open.faceit.com/data/v4";
const HISTORY_LIMIT: u32 = 20;

#[derive(Debug, Clone)]
pub struct Profile {
    pub nickname: String,
    pub elo: Option<i64>,
    pub level: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct FaceitMatch {
    /// e.g. `1-dedf8bcf-4570-49d2-b450-aaa3765f07c2`; FACEIT demo files are named after it.
    pub match_id: String,
    /// Unix seconds.
    pub finished_at: i64,
    pub my_score: Option<i64>,
    pub their_score: Option<i64>,
    pub won: Option<bool>,
    /// Match room, where the "Watch demo" button is.
    pub url: String,
}

fn get(path: &str, key: &str) -> Result<Value> {
    let mut resp = ureq::get(&format!("{API}{path}"))
        .header("Authorization", &format!("Bearer {key}"))
        .header("Accept", "application/json")
        .config()
        .http_status_as_error(false)
        .build()
        .call()
        .context("could not reach FACEIT")?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    match status {
        200 => serde_json::from_str(&body).context("unexpected reply from FACEIT"),
        401 | 403 => bail!("FACEIT rejected the API key. Check it on developers.faceit.com."),
        404 => bail!("FACEIT doesn't know that player."),
        429 => bail!("FACEIT rate limit hit. Try again in a minute."),
        s => Err(anyhow!("FACEIT returned HTTP {s}")),
    }
}

/// Looks up the player and their last matches. Blocking: call off the UI thread.
pub fn fetch(nickname: &str, key: &str) -> Result<(Profile, Vec<FaceitMatch>)> {
    let nickname = nickname.trim();
    if nickname.is_empty() || key.trim().is_empty() {
        bail!("Enter your FACEIT nickname and API key.");
    }
    let player = get(
        &format!("/players?nickname={}&game=cs2", urlencode(nickname)),
        key.trim(),
    )?;
    let player_id = player["player_id"]
        .as_str()
        .ok_or_else(|| anyhow!("FACEIT doesn't know that player."))?
        .to_string();
    let cs2 = &player["games"]["cs2"];
    let profile = Profile {
        nickname: player["nickname"].as_str().unwrap_or(nickname).to_string(),
        elo: cs2["faceit_elo"].as_i64(),
        level: cs2["skill_level"].as_i64(),
    };

    let history = get(
        &format!("/players/{player_id}/history?game=cs2&offset=0&limit={HISTORY_LIMIT}"),
        key.trim(),
    )?;
    let matches = history["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|m| parse_match(m, &player_id))
                .collect()
        })
        .unwrap_or_default();
    Ok((profile, matches))
}

fn parse_match(m: &Value, player_id: &str) -> Option<FaceitMatch> {
    let match_id = m["match_id"].as_str()?.to_string();
    let my_faction = ["faction1", "faction2"].into_iter().find(|f| {
        m["teams"][f]["players"]
            .as_array()
            .is_some_and(|ps| ps.iter().any(|p| p["player_id"] == player_id))
    });
    let score = &m["results"]["score"];
    let (my_score, their_score, won) = match my_faction {
        Some(f) => {
            let other = if f == "faction1" {
                "faction2"
            } else {
                "faction1"
            };
            (
                score[f].as_i64(),
                score[other].as_i64(),
                m["results"]["winner"].as_str().map(|w| w == f),
            )
        }
        None => (None, None, None),
    };
    let url = m["faceit_url"]
        .as_str()
        .map(|u| u.replace("{lang}", "en"))
        .unwrap_or_else(|| format!("https://www.faceit.com/en/cs2/room/{match_id}"));
    Some(FaceitMatch {
        finished_at: m["finished_at"].as_i64().unwrap_or(0),
        match_id,
        my_score,
        their_score,
        won,
        url,
    })
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_history_item() {
        let item: Value = serde_json::from_str(
            r#"{
              "match_id": "1-abc",
              "finished_at": 1733500000,
              "faceit_url": "https://www.faceit.com/{lang}/cs2/room/1-abc",
              "results": {"winner": "faction2", "score": {"faction1": 6, "faction2": 13}},
              "teams": {
                "faction1": {"players": [{"player_id": "other"}]},
                "faction2": {"players": [{"player_id": "me"}]}
              }
            }"#,
        )
        .unwrap();
        let m = parse_match(&item, "me").unwrap();
        assert_eq!(m.my_score, Some(13));
        assert_eq!(m.their_score, Some(6));
        assert_eq!(m.won, Some(true));
        assert_eq!(m.url, "https://www.faceit.com/en/cs2/room/1-abc");
    }

    #[test]
    fn encodes_nicknames() {
        assert_eq!(urlencode("n0me-_ x"), "n0me-_%20x");
    }
}
