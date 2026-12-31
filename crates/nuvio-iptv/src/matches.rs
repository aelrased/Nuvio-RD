//! Live sports matches: ESPN's public scoreboard (no key needed), parsed into simple match rows
//! for the Live TV matches tab. Ported in spirit from NuvioAstra's `services/matches.rs` (the
//! channel-EPG matching is left to the screen: it lists matches with their league and status).
use nuvio_net::HttpClient;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const ESPN: &str = "https://site.api.espn.com/apis/site/v2/sports";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);

/// League path and display name; one-event leagues (UFC, F1) mark a single event.
const LEAGUES: &[(&str, &str, bool)] = &[
    ("soccer/uefa.champions", "Champions League", false),
    ("soccer/eng.1", "Premier League", false),
    ("soccer/esp.1", "La Liga", false),
    ("soccer/ita.1", "Serie A", false),
    ("soccer/ger.1", "Bundesliga", false),
    ("soccer/fra.1", "Ligue 1", false),
    ("soccer/ksa.1", "Saudi Pro League", false),
    ("soccer/egy.1", "Egyptian Premier League", false),
    ("basketball/nba", "NBA", false),
    ("football/nfl", "NFL", false),
    ("baseball/mlb", "MLB", false),
    ("hockey/nhl", "NHL", false),
    ("racing/f1", "Formula 1", true),
    ("mma/ufc", "UFC", true),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    pub name: String,
    pub short: Option<String>,
    pub logo: Option<String>,
    pub score: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Match {
    pub league: String,
    /// The league's own crest, when ESPN sends one.
    #[serde(default)]
    pub league_logo: Option<String>,
    pub home: Team,
    pub away: Team,
    /// `pre`, `in` or `post`.
    pub state: String,
    /// ESPN's short status detail (e.g. `FT`, `67'`, `8:30 PM`).
    pub detail: Option<String>,
    /// Kickoff/start time in epoch milliseconds.
    pub start_ms: i64,
    /// TV networks ESPN lists for this fixture, where it is shown.
    #[serde(default)]
    pub broadcasts: Vec<String>,
}

impl Match {
    pub fn title(&self) -> String {
        if self.away.name.trim().is_empty() || self.away.name == self.home.name {
            self.home.name.clone()
        } else {
            format!("{} vs {}", self.home.name, self.away.name)
        }
    }
}

fn text(value: &serde_json::Value, path: &[&str]) -> Option<String> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    match current {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn team(value: &serde_json::Value, side: &str) -> Team {
    let side = value
        .get("competitors")
        .and_then(|c| c.as_array())
        .and_then(|rows| {
            rows.iter().find(|row| {
                row.get("homeAway")
                    .and_then(|v| v.as_str())
                    .is_some_and(|value| value.eq_ignore_ascii_case(side))
            })
        });
    let Some(side) = side else {
        return Team::default();
    };
    let name = text(side, &["team", "displayName"])
        .or_else(|| text(side, &["team", "name"]))
        .or_else(|| text(side, &["team", "shortDisplayName"]))
        .or_else(|| text(side, &["athlete", "displayName"]))
        .unwrap_or_default();
    Team {
        name,
        short: text(side, &["team", "abbreviation"]),
        logo: text(side, &["team", "logo"]).filter(|url| url.starts_with("http")),
        score: text(side, &["score"]),
    }
}

fn league_logo(json: &serde_json::Value, league: &str) -> Option<String> {
    let leagues = json.get("leagues").and_then(|value| value.as_array())?;
    let chosen = leagues
        .iter()
        .find(|item| text(item, &["name"]).is_some_and(|name| name.eq_ignore_ascii_case(league)))
        .or_else(|| leagues.first())?;
    let logos = chosen.get("logos").and_then(|value| value.as_array())?;
    let default = logos
        .iter()
        .find(|logo| {
            logo.get("rel")
                .and_then(|rel| rel.as_array())
                .is_some_and(|rels| rels.iter().any(|rel| rel.as_str() == Some("default")))
        })
        .or_else(|| logos.first());
    default
        .and_then(|logo| text(logo, &["href"]))
        .filter(|url| url.starts_with("http"))
}

fn broadcasts(competition: &serde_json::Value) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let Some(entries) = competition.get("broadcasts").and_then(|value| value.as_array()) else {
        return names;
    };
    for entry in entries {
        let Some(list) = entry.get("names").and_then(|value| value.as_array()) else {
            continue;
        };
        for name in list.iter().filter_map(|name| name.as_str()).map(str::trim) {
            if !name.is_empty() && !names.iter().any(|known| known == name) {
                names.push(name.to_string());
            }
        }
    }
    names
}

/// Parses an ESPN scoreboard answer (`/scoreboard`) for one league.
pub fn parse_scoreboard(league: &str, body: &str) -> Vec<Match> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let logo = league_logo(&json, league);
    let Some(events) = json.get("events").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    events
        .iter()
        .filter_map(|event| {
            let date = text(event, &["date"])?;
            // `2026-01-01T20:00Z` → epoch ms (UTC assumed, no external date crate).
            let start_ms = parse_iso_ms(&date).unwrap_or(0);
            let competition = event
                .get("competitions")
                .and_then(|c| c.as_array())
                .and_then(|rows| rows.first())
                .unwrap_or(event);
            let state = text(competition, &["status", "type", "state"])
                .or_else(|| text(event, &["status", "type", "state"]))
                .unwrap_or_else(|| "pre".into());
            let detail = text(competition, &["status", "type", "shortDetail"])
                .or_else(|| text(event, &["status", "type", "shortDetail"]))
                .or_else(|| text(event, &["status", "type", "detail"]));
            let name = text(event, &["name"]);
            let mut home = team(competition, "home");
            let mut away = team(competition, "away");
            if home.name.is_empty() && away.name.is_empty() {
                if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
                    home.name = name;
                } else {
                    return None;
                }
            }
            if home.name.is_empty() {
                home.name = away.name.clone();
            }
            away.name = away.name.trim().trim_start_matches("at ").to_string();
            if away.name.is_empty() || away.name == home.name {
                away = Team::default();
            }
            Some(Match {
                league: league.to_string(),
                league_logo: logo.clone(),
                home,
                away,
                state,
                detail,
                start_ms,
                broadcasts: broadcasts(competition),
            })
        })
        .collect()
}

/// Minimal ISO-8601 UTC parser for `YYYY-MM-DDTHH:MM[:SS][Z|±HH:MM]`.
fn parse_iso_ms(value: &str) -> Option<i64> {
    let b = value.as_bytes();
    if b.len() < 16 {
        return None;
    }
    let num = |range: std::ops::Range<usize>| value.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hour, minute) = (num(11..13)?, num(14..16)?);
    let (second, at) = if b.get(16) == Some(&b':') && b.len() >= 19 {
        (num(17..19)?, 19)
    } else {
        (0, 16)
    };
    // days_from_civil
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let mut seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    // Optional numeric offset after the time: `+HH:MM` / `-HH:MM` (`Z` means UTC).
    if matches!(b.get(at), Some(b'+' | b'-')) && b.len() >= at + 6 {
        let sign = if b[at] == b'-' { 1 } else { -1 };
        let oh = num(at + 1..at + 3)?;
        let om = num(at + 4..at + 6)?;
        seconds += sign * (oh * 3600 + om * 60);
    }
    Some(seconds * 1000)
}

/// Fetches and parses every league scoreboard in [`LEAGUES`]; failures just leave that league out.
pub async fn fetch_matches(http: &HttpClient) -> Vec<Match> {
    let tasks = LEAGUES.iter().map(|&(path, name, _)| {
        let url = format!("{ESPN}/{path}/scoreboard");
        async move {
            let body = tokio::time::timeout(REQUEST_TIMEOUT, http.get_text(&url, &[], false))
                .await
                .ok()?
                .ok()?;
            Some(parse_scoreboard(name, &body))
        }
    });
    let results = futures::future::join_all(tasks).await;
    let mut out: Vec<Match> = results.into_iter().flatten().flatten().collect();
    out.sort_by(|a, b| {
        let rank = |m: &Match| match m.state.as_str() {
            "in" => 0,
            "pre" => 1,
            _ => 2,
        };
        rank(a).cmp(&rank(b)).then(a.start_ms.cmp(&b.start_ms))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoreboards_parse_teams_and_states() {
        let body = r#"{"leagues":[{"name":"Premier League","logos":[{"href":"https://i/league.png","rel":["full","default"]}]}],"events":[{
            "date":"2026-01-01T20:00Z",
            "name":"Team A at Team B",
            "competitions":[{
                "status":{"type":{"state":"in","shortDetail":"67'"}},
                "competitors":[
                    {"homeAway":"home","score":"2","team":{"displayName":"Team B","abbreviation":"B","logo":"https://i/b.png"}},
                    {"homeAway":"away","score":"1","team":{"displayName":"Team A","abbreviation":"A"}}
                ],
                "broadcasts":[{"names":["Sky Sports","ESPN"]},{"names":["ESPN"]}]
            }]
        },{"date":"2026-01-02T18:30:00Z","name":"Fight Night","competitions":[{"status":{"type":{"state":"pre","shortDetail":"8:30 PM"}},"competitors":[]}]}]}"#;
        let matches = parse_scoreboard("Premier League", body);
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].title(), "Team B vs Team A");
        assert_eq!(matches[0].state, "in");
        assert_eq!(matches[0].detail.as_deref(), Some("67'"));
        assert_eq!(matches[0].home.score.as_deref(), Some("2"));
        assert_eq!(matches[0].league_logo.as_deref(), Some("https://i/league.png"));
        assert_eq!(matches[0].broadcasts, ["Sky Sports", "ESPN"]);
        assert!(matches[0].start_ms > 0);
        assert_eq!(matches[1].title(), "Fight Night");
        assert_eq!(matches[1].away.name, "");
        assert!(parse_scoreboard("X", "<html>").is_empty());
    }

    #[test]
    fn iso_times_parse_utc_and_offsets() {
        assert_eq!(parse_iso_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso_ms("1970-01-01T01:00:00+01:00"), Some(0));
        assert_eq!(parse_iso_ms("nope"), None);
    }
}
