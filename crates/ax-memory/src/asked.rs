//! What the person asked before that reads like a prompt.
//!
//! A new chat that gets a task ("zet de maandtotalen onderaan de lijst") is
//! given the earlier requests of other chats that say the same, with how each
//! ended. [`crate::subject`] needs a name the history writes as one; most tasks
//! name a part of the product in everyday words, and then it is the words
//! together that tell what the task is about.
//!
//! A request is like the prompt when it shares two or more words with it
//! (endings off, so "lijsten" is "lijst"; function words, web addresses and
//! pasted blocks left out) and those words are enough of both: of the prompt,
//! each word by how rare it is in what was asked before, and of the request
//! itself, by count, since a long pasted document shares words with
//! everything. The geometric mean of the two shares is [`LIKE`] or more.
//!
//! How rare a word is, is counted in the request lines of the kept turns (a
//! turn's title): a turn's body holds the agent's answer too, and an answer
//! names everything ("spec" is in a third of the bodies and in one request
//! line in seventy, recall lab 2026-12-23).
//!
//! This module reads the kept turns. The session registry holds chats ax kept
//! no turn of; the caller reads those ([`Question::registry_words`]), has
//! them weighed here ([`Question::like`]) and gives both as one ([`pick`]).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

use ax_utils::errors::{AxError, DatabaseError};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::subject::{
    bare_id, chat_key_of, clip, clip_end, day_of, is_person, one_line, request_key, turn_request,
};

/// Characters the block may use.
pub const ASKED_BUDGET_CHARS: usize = 1_500;
/// Requests the block gives in full at most, one per chat.
pub const ASKED_ITEMS: usize = 3;
/// Requests it names beside those as possibly alike: the request only.
pub const MAYBE_ITEMS: usize = 3;
/// Characters of a request that is named as possibly alike.
const MAYBE_CHARS: usize = 110;
/// How alike a request is at least: the geometric mean of the share of the
/// prompt its words carry and the share of the request they are. Words tell
/// little below this: on the owner's own first prompts a third of the
/// requests given at 0.32 were about the same thing (19 of 53), half at 0.4
/// (14 of 26) and nine in ten at 0.5 (9 of 10; on the other set 2 of 3).
/// Recall lab, 2026-12-23.
const LIKE: f64 = 0.5;
/// From here a request is named as possibly alike, in one short line with
/// the request only: between 0.4 and 0.5 one in four was about the same thing
/// on first prompts of real chats (6 of 25), half on later prompts (15 of 31).
/// Too few to spend an answer on and enough to name, as the agent that reads
/// the line can tell and read the one that fits (recall lab, 2026-12-24).
const LIKE_MAYBE: f64 = 0.4;
/// The lowest likeness any reader uses: from here a request counts for a
/// session that also worked on the subject the prompt names
/// ([`crate::subject::rank_alike`]). The two together told related work in 12
/// of 15 judged cases (4 of 10 on older prompts no rule was built on); alone,
/// whatever its session, such a request did in one of five (2026-12-24).
pub const LIKE_SUBJECT: f64 = 0.25;
/// Words of a request that are read, function words not counted.
const HEAD_WORDS: usize = 60;
/// Words a request shares with the prompt at least.
const MIN_SHARED: usize = 2;
/// Words the prompt has at least that the kept turns hold: two words are a
/// command ("merge naar main"), and what it was like last time says little.
const MIN_PROMPT_WORDS: usize = 3;
/// Words a request has at least: two words are like any prompt that has them.
const MIN_REQUEST_WORDS: usize = 3;
/// A word in more than this share of the request lines says nothing.
const COMMON_SHARE: f64 = 0.2;
/// Kept turns that are looked at for one word at most, the newest first.
const WORD_ROWS: i64 = 1_000;
/// Kept turns there are at least before a word's rarity means anything.
const MIN_TURNS: i64 = 30;
/// Kept turns that are read for one prompt at most.
const MAX_CANDIDATES: usize = 600;
/// Words of the prompt the session registry is asked for: the rarest ones,
/// each in at most [`RARE_SHARE`] of the kept turns.
const REGISTRY_WORDS: usize = 4;
const RARE_SHARE: f64 = 0.05;
/// The same prompt again within this time gets the same block: the prompt
/// hook and the agent's own preflight both ask.
const SAME_PROMPT_MS: i64 = 120_000;
/// Chats the shown-state file keeps, and for how long.
const STATE_MAX_CHATS: usize = 60;
const STATE_MAX_AGE_MS: i64 = 7 * 24 * 3600 * 1000;
const STATE_FILE: &str = "asked-shown.json";

/// Words that say nothing about what a request is about: articles, pronouns,
/// auxiliaries, adverbs and the verbs every request has, Dutch and English.
const STOP: &str = "the and for with that this from into what when how are was were you your can will should would \
make add use all but not have has now then also been being does did done just only more most some \
any its our their them they there here than too very get got let please which who whom whose why \
where about after before again one two yes okay continue each every other another such same still \
even ever never always often must may might shall could need needs want wants like see look know \
think sure thing things something anything everything nothing someone way lot bit much many few \
less least new old good bad better best well back out off over under between through during \
without within against because since until while although though however instead already yet soon \
maybe perhaps really actually currently first second last next keep put take give show tell say \
says said ask asked going gone went come came made making using used able own both either neither \
else these those him her his she had having doing don doesn didn isn aren wasn won cannot via per \
etc een het van voor met dat die niet ook nog wat hoe dan dus als maar dit deze hier daar waar wel \
geen naar bij uit aan zijn ben bent waren wordt worden werd heb hebt heeft hebben kan kun kunt \
kunnen moet moeten mag wil wilt willen zal zou zullen zouden gaan gaat doen doe doet deed gedaan \
maken maakt maak gemaakt krijg krijgt gekregen zie ziet zien laat laten weten weet jij jou jouw \
mij mijn hem haar ons onze zij hun wij jullie alles iets niks niets heel graag gewoon echt \
helemaal goed klaar totaal sinds steeds straks gelijk nieuwe nieuw wanneer eens elke alle andere \
veel meer door ervan eruit tot omdat zodat indien enkel vanaf zelf ding dingen zaken werkt werken \
geef gegeven geven staat staan komt komen ging moest nodig zeker natuurlijk misschien prima oke \
breng allebei één beide eerst ruim soort zorg zorgen zorgt ervoor erbij ermee eraan erin erop \
erachter ernaar erna erover erdoor ertussen eronder daarna daarbij daarvoor daarnaast daarmee \
daarin daarop daarom daardoor daarvan daarover daaruit daaraan daarheen hierbij hiervoor hierna \
hiermee hierin hierop hierdoor hiervan hierover hieruit hieraan waarom waardoor waarbij waarmee \
waarin waarop waarvan waarover waaruit waaraan waarvoor waarna namelijk bijvoorbeeld volgens toch \
weer alleen altijd nooit vaak soms zoals zodra terwijl tijdens tussen tegen zonder binnen buiten \
onder boven achter naast rond rondom omtrent betreft betrekking mogen hoeven hoeft hoef vind vindt \
vinden lijkt lijken denk denken bedoel bedoelt betekent beter mooi mooier leuk leuker groot grote \
klein kleine eigenlijk volledig volledige huidige juiste goede hele geheel gehele allemaal iedere \
ieder elk verder erg zeer nogal redelijk behoorlijk ongeveer bijna ander anders zelfde dezelfde \
hetzelfde manier wijze keer stuk aantal moment momenteel liefst liever sowieso minimaal maximaal \
eventueel uiteindelijk vervolgens tevens echter immers iemand niemand ergens nergens overal ooit \
net pas reeds alvast meteen direct daarnet zojuist later eerder vroeger vandaag morgen gisteren \
zowel noch ofwel hetzij tenzij mits hoewel ofschoon aangezien doordat nadat voordat totdat opdat \
alsof kijk kijken bekijk doorgaan gebeurt gebeuren gebeurd mogelijk mogelijkheid onmogelijk";

fn db_err(e: impl std::fmt::Display) -> AxError {
    AxError::Database(DatabaseError::new(e.to_string()))
}

fn stop_words() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| STOP.split_whitespace().collect())
}

/// `text` without its fenced blocks and web addresses: a pasted log or page
/// element and the words of a link are not what the person asked.
fn spoken(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            inside = !inside;
            continue;
        }
        if inside {
            continue;
        }
        for chunk in line.split_whitespace() {
            let lower = chunk.to_lowercase();
            if lower.contains("://") || lower.starts_with("www.") {
                continue;
            }
            out.push_str(chunk);
            out.push(' ');
        }
        out.push('\n');
    }
    out
}

/// A word without its plural or diminutive ending, so "lijsten", "lijstje"
/// and "lijst" are one word, and "sessies" and "sessie". No dictionary: a
/// word is only shortened, never changed into another.
pub fn stem(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let ends = |suffix: &str| word.ends_with(suffix);
    let cut = |n: usize| -> String { chars[..chars.len() - n].iter().collect() };
    if chars.len() >= 6 {
        for suffix in ["tjes", "jes", "tje", "en", "je"] {
            let n = suffix.chars().count();
            if ends(suffix) && chars.len() - n >= 4 {
                let mut out: Vec<char> = chars[..chars.len() - n].to_vec();
                // "knoppen" is "knop": the consonant was doubled for the ending.
                if suffix == "en" && out.len() >= 4 {
                    let last = out[out.len() - 1];
                    if last == out[out.len() - 2] && !"aeiou".contains(last) {
                        out.pop();
                    }
                }
                return out.into_iter().collect();
            }
        }
    }
    let mut out = if chars.len() >= 5 && ends("s") && !ends("ss") {
        cut(1)
    } else {
        word.to_string()
    };
    if out.chars().count() >= 6 && out.ends_with('e') {
        out.pop();
    }
    out
}

/// The words of a request that say what it is about, endings off, in the
/// order written: the first [`HEAD_WORDS`] of them, each once.
pub fn words(text: &str) -> Vec<String> {
    let stop = stop_words();
    let mut out: Vec<String> = Vec::new();
    let mut read = 0;
    for token in spoken(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let word = token.to_lowercase();
        if word.chars().count() < 3
            || word.chars().all(|c| c.is_ascii_digit())
            || stop.contains(word.as_str())
        {
            continue;
        }
        // "krijgen" is the function word "krijg" with an ending.
        let stem = stem(&word);
        if stop.contains(stem.as_str()) {
            continue;
        }
        read += 1;
        if read > HEAD_WORDS {
            break;
        }
        if !out.contains(&stem) {
            out.push(stem);
        }
    }
    out
}

/// A request of another chat that reads like the prompt.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    /// The session id, `conv:<key>` for a turn that names only its chat key,
    /// `day:<date>` for a turn that names no chat, or a recorded chat's id.
    pub key: String,
    /// The turn memory (`ax_recall id=<id>`), or `<chat>#<entry>` for a chat.
    pub id: String,
    pub at_ms: i64,
    pub request: String,
    /// The end of the answer; empty when none is kept.
    pub outcome: String,
    /// A chat of the session registry that ax kept no turn of.
    pub chat: bool,
    /// How alike it is to the prompt, 0.0 to 1.0.
    pub like: f64,
    /// The words it shares with the prompt.
    pub shared: Vec<String>,
}

impl Asked {
    /// Alike enough to give with how it ended; below that it is named as
    /// possibly alike ([`LIKE`], [`LIKE_MAYBE`]).
    pub fn sure(&self) -> bool {
        self.like >= LIKE
    }
}

/// A prompt as its words, each with what it weighs in the kept turns.
#[derive(Debug, Clone)]
pub struct Question {
    /// The words the kept turns hold and not too many of them do.
    words: Vec<(String, f64)>,
    total: f64,
    /// The kept turns that hold each word (rows of the turn index).
    rows: HashMap<String, Vec<i64>>,
    /// A word weighs this or more when at most [`RARE_SHARE`] of the turns hold it.
    rare: f64,
    /// The fixed sentences of the prompt, each as the words it starts with: a
    /// request that holds one is weighed without it.
    fixed: Vec<String>,
}

async fn kept_turns(pool: &SqlitePool) -> Result<i64, AxError> {
    sqlx::query_scalar(
        "SELECT count(*) FROM memories WHERE kind = 'turn' AND COALESCE(enabled, 1) = 1",
    )
    .fetch_one(pool)
    .await
    .map_err(db_err)
}

/// The kept turns whose request or answer holds a word that starts with
/// `stem`, the newest first, up to `limit`: the turns worth reading for it.
async fn rows_with(pool: &SqlitePool, stem: &str, limit: i64) -> Result<Vec<i64>, AxError> {
    let matcher = format!("{{title body}} : \"{}\"*", stem.replace('"', ""));
    crate::store::retry_locked(|| {
        sqlx::query_scalar(
            "SELECT rowid FROM memories_turns_fts WHERE memories_turns_fts MATCH ?1
         ORDER BY rowid DESC LIMIT ?2",
        )
        .bind(matcher.as_str())
        .bind(limit)
        .fetch_all(pool)
    })
    .await
    .map_err(db_err)
}

/// In how many kept turns the request line holds a word that starts with
/// `stem`: how rare the word is in what was asked.
async fn asked_with(pool: &SqlitePool, stem: &str) -> Result<i64, AxError> {
    let matcher = format!("{{title}} : \"{}\"*", stem.replace('"', ""));
    crate::store::retry_locked(|| {
        sqlx::query_scalar(
            "SELECT count(*) FROM memories m
         WHERE m.kind = 'turn' AND COALESCE(m.enabled, 1) = 1
           AND m.rowid IN (SELECT rowid FROM memories_turns_fts WHERE memories_turns_fts MATCH ?1)",
        )
        .bind(matcher.as_str())
        .fetch_one(pool)
    })
    .await
    .map_err(db_err)
}

/// Words a sentence has at least to be looked up as a fixed text.
const FIXED_WORDS: usize = 5;
/// Words of a sentence that are looked up, from its start.
const FIXED_PHRASE_WORDS: usize = 12;
/// Other chats that hold a sentence word for word and make it a fixed text.
const FIXED_CHATS: i64 = 3;
/// Sentences of a prompt that are looked up at most.
const FIXED_SENTENCES: usize = 8;

/// The words a sentence starts with, as they are looked up; `None` for a
/// sentence too short to be a fixed text.
fn phrase_of(sentence: &str) -> Option<String> {
    let tokens: Vec<String> = sentence
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    (tokens.len() >= FIXED_WORDS).then(|| {
        tokens
            .iter()
            .take(FIXED_PHRASE_WORDS)
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    })
}

/// `text` without the sentences that start with one of `fixed`.
fn without_sentences(text: &str, fixed: &[String]) -> String {
    spoken(text)
        .split_inclusive(['.', '!', '?', '\n'])
        .filter(|sentence| phrase_of(sentence).is_none_or(|p| !fixed.contains(&p)))
        .collect()
}

/// The prompt without its fixed sentences, and those sentences as the words
/// they start with. A sentence of five words or more that three chats hold
/// word for word is a fixed text: what a host puts around a plan
/// ("Implement the plan as specified, …"), a standing instruction. Two
/// requests that share it are not alike for it: four of the fourteen
/// unrelated requests the section gave for later prompts of real sessions
/// shared only such sentences, each held by seven or eight earlier chats
/// (recall lab, 2026-12-24).
async fn without_fixed_sentences(pool: &SqlitePool, prompt: &str) -> (String, Vec<String>) {
    let text = spoken(prompt);
    let mut out = String::with_capacity(text.len());
    let mut fixed = Vec::new();
    let mut looked = 0;
    for sentence in text.split_inclusive(['.', '!', '?', '\n']) {
        if let Some(phrase) = phrase_of(sentence).filter(|_| looked < FIXED_SENTENCES) {
            looked += 1;
            let matcher = format!("{{title body}} : \"{phrase}\"");
            let chats: i64 = crate::store::retry_locked(|| {
                sqlx::query_scalar(
                "SELECT count(DISTINCT COALESCE(NULLIF(m.session_id, ''), m.id)) FROM memories m
                 WHERE m.kind = 'turn' AND COALESCE(m.enabled, 1) = 1
                   AND m.rowid IN (SELECT rowid FROM memories_turns_fts WHERE memories_turns_fts MATCH ?1)",
                )
                .bind(matcher.as_str())
                .fetch_one(pool)
            })
            .await
            .unwrap_or(0);
            if chats >= FIXED_CHATS {
                fixed.push(phrase);
                continue;
            }
        }
        out.push_str(sentence);
    }
    (out, fixed)
}

/// `prompt` as a question to the history. `None` when there is nothing to go
/// on: a reply ("ja, doe maar"), fewer than three words the kept turns hold
/// once its fixed sentences are left out, or a history too short for a word's
/// rarity to mean anything.
pub async fn question(pool: &SqlitePool, prompt: &str) -> Result<Option<Question>, AxError> {
    if crate::intel::is_reply(prompt) {
        return Ok(None);
    }
    let (prompt, fixed) = without_fixed_sentences(pool, prompt).await;
    let asked = words(&prompt);
    if asked.len() < MIN_PROMPT_WORDS {
        return Ok(None);
    }
    let turns = kept_turns(pool).await?;
    if turns < MIN_TURNS {
        return Ok(None);
    }
    let most = ((turns as f64 * COMMON_SHARE) as i64).max(8);
    let weight = |held: f64| ((turns as f64 + 1.0) / (held + 0.5)).ln();
    let mut out = Question {
        words: Vec::new(),
        total: 0.0,
        rows: HashMap::new(),
        rare: weight((turns as f64 * RARE_SHARE).max(1.0)),
        fixed,
    };
    for word in asked {
        // A word no request line holds cannot be weighed; one most hold says nothing.
        let held = asked_with(pool, &word).await?;
        if held == 0 || held > most {
            continue;
        }
        let w = weight(held as f64);
        out.total += w;
        out.words.push((word.clone(), w));
        out.rows
            .insert(word.clone(), rows_with(pool, &word, WORD_ROWS).await?);
    }
    if out.words.len() < MIN_PROMPT_WORDS {
        return Ok(None);
    }
    Ok(Some(out))
}

impl Question {
    /// How alike `request` is to the prompt and the words they share. `None`
    /// when it is not alike enough (see the module text).
    pub fn like(&self, request: &str) -> Option<(f64, Vec<String>)> {
        let theirs = if self.fixed.is_empty() {
            words(request)
        } else {
            words(&without_sentences(request, &self.fixed))
        };
        if theirs.len() < MIN_REQUEST_WORDS {
            return None;
        }
        let shared: Vec<&(String, f64)> = self
            .words
            .iter()
            .filter(|(w, _)| theirs.contains(w))
            .collect();
        if shared.len() < MIN_SHARED {
            return None;
        }
        let carried: f64 = shared.iter().map(|(_, w)| w).sum::<f64>() / self.total;
        let part = shared.len() as f64 / theirs.len() as f64;
        let like = (carried * part).sqrt();
        (like >= LIKE_SUBJECT).then(|| (like, shared.iter().map(|(w, _)| w.clone()).collect()))
    }

    /// The words to look up in another store: the rarest ones, as they are
    /// written at the start of every form of the word. A request there is
    /// worth reading when it holds one of them.
    pub fn registry_words(&self) -> Vec<String> {
        let mut rare: Vec<&(String, f64)> =
            self.words.iter().filter(|(_, w)| *w >= self.rare).collect();
        rare.sort_by(|a, b| b.1.total_cmp(&a.1));
        rare.into_iter()
            .take(REGISTRY_WORDS)
            .map(|(w, _)| w.clone())
            .collect()
    }
}

/// A turn memory as read: id, session, title, body, written at.
type TurnColumns = (String, Option<String>, String, String, i64);

/// The kept turns of other chats whose request reads like the question,
/// without the turns of `own`, the chat that asks under each id it has.
pub async fn kept_like(
    pool: &SqlitePool,
    question: &Question,
    own: &[String],
) -> Result<Vec<Asked>, AxError> {
    let is_own = |session: &str| {
        !session.is_empty()
            && own
                .iter()
                .any(|id| id == session || bare_id(id) == bare_id(session))
    };
    // A turn is worth reading when it holds two of the words.
    let mut held: HashMap<i64, (usize, f64)> = HashMap::new();
    for (word, weight) in &question.words {
        for row in question.rows.get(word).into_iter().flatten() {
            let entry = held.entry(*row).or_insert((0, 0.0));
            entry.0 += 1;
            entry.1 += weight;
        }
    }
    let mut rows: Vec<(i64, f64)> = held
        .into_iter()
        .filter(|(_, (n, _))| *n >= MIN_SHARED)
        .map(|(row, (_, w))| (row, w))
        .collect();
    rows.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)));
    rows.truncate(MAX_CANDIDATES);
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let marks = vec!["?"; rows.len()].join(",");
    let sql = format!(
        "SELECT id, session_id, title, body, created_at FROM memories
         WHERE kind = 'turn' AND COALESCE(enabled, 1) = 1 AND rowid IN ({marks})"
    );
    let mut query = sqlx::query_as::<_, TurnColumns>(sqlx::AssertSqlSafe(sql));
    for (row, _) in &rows {
        query = query.bind(*row);
    }
    let mut out = Vec::new();
    for (id, session, title, body, at_ms) in query.fetch_all(pool).await.map_err(db_err)? {
        let session = session.unwrap_or_default();
        if is_own(&session) {
            continue;
        }
        let request = turn_request(&title, &body);
        if !is_person(&request) {
            continue;
        }
        let Some((like, shared)) = question.like(&request) else {
            continue;
        };
        out.push(Asked {
            key: chat_key_of(&session, &body, at_ms),
            id,
            at_ms,
            request,
            outcome: crate::turns::turn_outcome(&body).unwrap_or("").to_string(),
            chat: false,
            like,
            shared,
        });
    }
    Ok(out)
}

/// The requests to give: the most alike first, one per chat, `limit` at most.
/// `chats` are another store's requests, weighed with [`Question::like`]; one
/// the kept turns have too is given once, from the kept turns. `skip` says
/// which ones the chat that asks has already.
pub fn pick(
    kept: Vec<Asked>,
    chats: Vec<Asked>,
    limit: usize,
    skip: &dyn Fn(&Asked) -> bool,
) -> Vec<Asked> {
    let kept_requests: HashSet<String> = kept
        .iter()
        .map(|a| request_key(&a.request))
        .filter(|k| !k.is_empty())
        .collect();
    let mut all = kept;
    all.extend(chats.into_iter().filter(|a| {
        let key = request_key(&a.request);
        key.is_empty() || !kept_requests.contains(&key)
    }));
    // Less alike than this counts only with a subject ([`LIKE_SUBJECT`]).
    all.retain(|a| a.like >= LIKE_MAYBE);
    all.sort_by(|a, b| b.like.total_cmp(&a.like).then(b.at_ms.cmp(&a.at_ms)));
    let mut seen: HashSet<String> = HashSet::new();
    let mut asked: HashSet<String> = HashSet::new();
    let mut out: Vec<Asked> = Vec::new();
    let mut maybe = 0;
    for item in all {
        // The most alike in full, then up to [`MAYBE_ITEMS`] as possibly alike.
        if (item.sure() && out.len() == limit) || (!item.sure() && maybe == MAYBE_ITEMS) {
            continue;
        }
        // The same request sent to three chats is one thing asked before.
        let request = request_key(&item.request);
        if skip(&item)
            || seen.contains(bare_id(&item.key))
            || (!request.is_empty() && asked.contains(&request))
        {
            continue;
        }
        seen.insert(bare_id(&item.key).to_string());
        if !request.is_empty() {
            asked.insert(request);
        }
        maybe += usize::from(!item.sure());
        out.push(item);
    }
    out
}

fn name_of(item: &Asked) -> String {
    if item.chat {
        return format!("chat {}", item.key);
    }
    match item.key.split_once(':') {
        Some(("conv", key)) => format!("chat {key}"),
        Some(("day", _)) => "a turn that names no chat".to_string(),
        _ => format!("session {}", item.key),
    }
}

/// The text of the block for `items`, within `budget` characters. Empty for
/// no items.
pub fn format_asked(items: &[Asked], budget: usize) -> String {
    if items.is_empty() {
        return String::new();
    }
    // The ones that are possibly alike: a line each, the request only.
    let mut pointers = String::new();
    for item in items.iter().filter(|i| !i.sure()) {
        let mut line = format!(
            "- {}, {}: \"{}\".",
            day_of(item.at_ms),
            name_of(item),
            clip(&item.request, MAYBE_CHARS)
        );
        if !item.chat {
            line.push_str(&format!(" Turn: {}.", item.id));
        }
        pointers.push_str(&line);
        pointers.push('\n');
    }
    let sure: Vec<&Asked> = items.iter().filter(|i| i.sure()).collect();
    let chats = items.iter().any(|i| i.chat);
    let foot = format!(
        "A turn in full: ax_recall id=<turn>.{}",
        if chats {
            " A session or a chat: ax_history fromSession=<id>."
        } else {
            " A session: ax_history fromSession=<session>."
        }
    );
    if sure.is_empty() {
        return format!(
            "Possibly asked before in other chats (requests that read somewhat like this prompt, from every kept turn and recorded chat; the request only):\n{pointers}{foot}"
        );
    }
    if !pointers.is_empty() {
        pointers = format!("Possibly alike too (the request only):\n{pointers}");
    }
    let budget = budget.saturating_sub(pointers.chars().count());
    let items: Vec<Asked> = sure.into_iter().cloned().collect();
    let items = items.as_slice();
    let head = "Asked before in other chats (the requests most like this prompt, from every kept turn and recorded chat):\n";
    let room = budget.saturating_sub(head.chars().count() + foot.chars().count());
    let share = room / items.len();
    let mut out = String::from(head);
    for item in items {
        let lead = format!("- {}, {}: ", day_of(item.at_ms), name_of(item));
        let tail = if item.chat {
            String::new()
        } else {
            format!(" Turn: {}.", item.id)
        };
        // 24: the quotes and the words between the request and how it ended.
        let left = share.saturating_sub(lead.chars().count() + tail.chars().count() + 24);
        let ask_room = (left / 2).clamp(60, 220);
        let mut line = format!("{lead}\"{}\"", clip(&item.request, ask_room));
        if !item.outcome.trim().is_empty() {
            let end_room = left.saturating_sub(ask_room).clamp(60, 320);
            line.push_str(&format!(
                ". It ended: \"{}\"",
                clip_end(&item.outcome, end_room)
            ));
        }
        line.push('.');
        line.push_str(&tail);
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str(&pointers);
    out.push_str(&foot);
    out
}

// ------------------------------------------------------------ what a chat got

/// What one chat got of what was asked before.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatState {
    /// The requests given, by id.
    shown: BTreeSet<String>,
    at_ms: i64,
    /// The last prompt and the block it got.
    prompt: String,
    block: String,
    /// Other ids this chat is known by: the host's, an importer's.
    #[serde(default)]
    aliases: BTreeSet<String>,
}

fn state_path(root: &Path) -> std::path::PathBuf {
    crate::intel::intel_dir(root).join(STATE_FILE)
}

fn load_state(root: &Path) -> HashMap<String, ChatState> {
    std::fs::read_to_string(state_path(root))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_state(root: &Path, mut state: HashMap<String, ChatState>, now_ms: i64) {
    state.retain(|_, s| now_ms - s.at_ms <= STATE_MAX_AGE_MS);
    if state.len() > STATE_MAX_CHATS {
        let mut by_age: Vec<(String, i64)> =
            state.iter().map(|(k, s)| (k.clone(), s.at_ms)).collect();
        by_age.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        for (key, _) in by_age.into_iter().skip(STATE_MAX_CHATS) {
            state.remove(&key);
        }
    }
    let path = state_path(root);
    if let Some(dir) = path.parent() {
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
    }
    if let Ok(raw) = serde_json::to_string(&state) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, raw).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// Where a chat stands when it asks a prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Begin {
    /// The same prompt a moment ago in this chat: the block it got then.
    Again(String),
    /// The prompt hook gave this prompt its block a moment ago, under the id
    /// the host gives the chat: nothing is said twice.
    Given,
    /// Look: the requests this chat already got, and the other ids it is
    /// known by.
    Look {
        shown: BTreeSet<String>,
        aliases: Vec<String>,
    },
}

/// The other ids chat `session` is known by, as far as an earlier prompt of
/// it showed them.
pub fn known_aliases(root: &Path, session: &str) -> Vec<String> {
    if session.is_empty() {
        return Vec::new();
    }
    load_state(root)
        .remove(session)
        .map(|state| state.aliases.into_iter().collect())
        .unwrap_or_default()
}

/// Where chat `session` stands for `prompt` (see [`Begin`]).
pub fn begin(root: &Path, session: &str, prompt: &str, now_ms: i64) -> Begin {
    let asked = one_line(prompt);
    if session.is_empty() || asked.is_empty() {
        return Begin::Look {
            shown: BTreeSet::new(),
            aliases: Vec::new(),
        };
    }
    let mut all = load_state(root);
    let recent = |s: &ChatState| {
        !s.block.is_empty()
            && s.prompt == asked
            && (0..=SAME_PROMPT_MS).contains(&(now_ms - s.at_ms))
    };
    if let Some(state) = all.get(session) {
        if recent(state) {
            return Begin::Again(state.block.clone());
        }
    }
    if let Some((host, hooked)) = all
        .iter()
        .filter(|(id, s)| id.as_str() != session && recent(s))
        .max_by_key(|(_, s)| s.at_ms)
        .map(|(id, s)| (id.clone(), s.clone()))
    {
        let mut aliases = hooked.aliases.clone();
        aliases.insert(host);
        all.insert(
            session.to_string(),
            ChatState {
                block: String::new(),
                aliases,
                ..hooked
            },
        );
        save_state(root, all, now_ms);
        return Begin::Given;
    }
    let state = all.remove(session).unwrap_or_default();
    Begin::Look {
        shown: state.shown,
        aliases: state.aliases.into_iter().collect(),
    }
}

/// Writes down what chat `session` got for `prompt`: `given` and the text of
/// the block (empty for none). `aliases` are other ids of the chat the caller
/// found, kept for its later prompts.
pub fn finish(
    root: &Path,
    session: &str,
    prompt: &str,
    now_ms: i64,
    given: &[Asked],
    block: &str,
    aliases: &[String],
) {
    if session.is_empty() {
        return;
    }
    let mut all = load_state(root);
    let mut state = all.remove(session).unwrap_or_default();
    // Nothing to remember for a chat that got nothing and is known by no other id.
    if given.is_empty() && aliases.is_empty() && state == ChatState::default() {
        return;
    }
    state.shown.extend(given.iter().map(|a| a.id.clone()));
    state
        .aliases
        .extend(aliases.iter().filter(|id| id.as_str() != session).cloned());
    state.at_ms = now_ms;
    state.prompt = one_line(prompt);
    state.block = block.to_string();
    all.insert(session.to_string(), state);
    save_state(root, all, now_ms);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_loses_its_ending_and_no_more() {
        assert_eq!(stem("lijsten"), "lijst");
        assert_eq!(stem("lijst"), "lijst");
        assert_eq!(stem("knoppen"), "knop");
        assert_eq!(stem("knopje"), "knop");
        assert_eq!(stem("sessies"), stem("sessie"));
        assert_eq!(stem("plannen"), "plan");
        assert_eq!(stem("skills"), "skill");
        assert_eq!(stem("rules"), "rule");
        assert_eq!(stem("changes"), stem("change"));
        // A short word and a word on "ss" keep what they have.
        assert_eq!(stem("bus"), "bus");
        assert_eq!(stem("access"), "access");
    }

    #[test]
    fn the_words_of_a_request_leave_out_what_says_nothing() {
        let w = words("ik wil dat de lijsten op https://example.test/page ook een knopje krijgen");
        assert_eq!(w, vec!["lijst", "knop"]);
        // A pasted block is not what the person asked.
        let w = words("de import faalt:\n```\nerror: column missing in table\n```\nlos het op");
        assert_eq!(w, vec!["import", "faalt", "los"]);
        // Each word once, and numbers are no words.
        assert_eq!(
            words("export export 2026 exports"),
            vec!["export".to_string()]
        );
    }

    fn question_of(weights: &[(&str, f64)]) -> Question {
        Question {
            words: weights.iter().map(|(w, n)| (w.to_string(), *n)).collect(),
            total: weights.iter().map(|(_, n)| n).sum(),
            rows: HashMap::new(),
            rare: 3.0,
            fixed: Vec::new(),
        }
    }

    #[test]
    fn a_request_is_alike_when_the_shared_words_are_enough_of_both() {
        let q = question_of(&[("label", 5.0), ("printer", 5.0), ("wachtrij", 4.0)]);
        // Two of three words, in a request of four: alike.
        let (like, shared) = q
            .like("de label printer drukt dubbele etiketten")
            .expect("alike");
        assert!(like > 0.5, "{like}");
        assert_eq!(shared, vec!["label", "printer"]);
        // The same two words in a long request: it is about much more.
        let long = format!(
            "label printer {}",
            (0..40)
                .map(|i| format!("woord{i}x"))
                .collect::<Vec<_>>()
                .join(" ")
        );
        assert!(q.like(&long).is_none());
        // One shared word is chance; two words are too little of a request.
        assert!(q.like("de printer staat uit vandaag helaas").is_none());
        assert!(q.like("label printer").is_none());
    }

    fn asked(key: &str, id: &str, request: &str, like: f64, chat: bool) -> Asked {
        Asked {
            key: key.into(),
            id: id.into(),
            at_ms: 1_700_000_000_000,
            request: request.into(),
            outcome: String::new(),
            chat,
            like,
            shared: Vec::new(),
        }
    }

    #[test]
    fn the_most_alike_are_given_one_per_chat_and_a_request_once() {
        let kept = vec![
            asked(
                "s1",
                "turn-a",
                "de label printer drukt dubbele etiketten af",
                0.6,
                false,
            ),
            asked(
                "s1",
                "turn-b",
                "label printer wachtrij loopt vast na tien stuks",
                0.5,
                false,
            ),
            asked(
                "s2",
                "turn-c",
                "kan de label printer ook op A5 drukken",
                0.4,
                false,
            ),
        ];
        let chats = vec![
            // The kept turns have this request: the chat is not said again.
            asked(
                "cur_s9",
                "cur_s9#4",
                "de label printer drukt dubbele etiketten af",
                0.6,
                true,
            ),
            asked(
                "cur_s7",
                "cur_s7#2",
                "label printer geeft een foutmelding bij opstarten",
                0.45,
                true,
            ),
        ];
        let picked = pick(kept.clone(), chats.clone(), 3, &|_| false);
        let ids: Vec<&str> = picked.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["turn-a", "cur_s7#2", "turn-c"]);
        // What the chat has already is left out.
        let picked = pick(kept, chats, 3, &|a| a.id == "turn-a");
        let ids: Vec<&str> = picked.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["turn-b", "cur_s7#2", "turn-c"]);
    }

    #[test]
    fn the_block_names_each_request_with_how_it_ended() {
        let mut one = asked(
            "s1",
            "turn-a",
            "de label printer drukt dubbele etiketten af",
            0.6,
            false,
        );
        one.outcome = "De wachtrij stuurde elke opdracht twee keer. Dat is hersteld.".into();
        let two = asked(
            "cur_s7",
            "cur_s7#2",
            "label printer geeft een fout",
            0.45,
            true,
        );
        let text = format_asked(&[one, two], ASKED_BUDGET_CHARS);
        assert!(text.contains("session s1: \"de label printer drukt dubbele etiketten af\""));
        assert!(text.contains("It ended: \"De wachtrij stuurde elke opdracht twee keer."));
        assert!(text.contains("Turn: turn-a."));
        assert!(text.contains("chat cur_s7: \"label printer geeft een fout\"."));
        assert!(text.contains("ax_history fromSession=<id>"));
        assert!(text.chars().count() <= ASKED_BUDGET_CHARS);
        assert_eq!(format_asked(&[], ASKED_BUDGET_CHARS), "");
    }

    #[test]
    fn a_request_less_alike_is_named_with_its_request_only() {
        let mut one = asked(
            "s1",
            "turn-a",
            "de label printer drukt dubbele etiketten af",
            0.6,
            false,
        );
        one.outcome = "De wachtrij stuurde elke opdracht twee keer. Dat is hersteld.".into();
        let mut two = asked(
            "s2",
            "turn-b",
            "label printer wachtrij loopt vast na tien stuks",
            0.45,
            false,
        );
        two.outcome = "De wachtrij is geleegd.".into();
        let three = asked(
            "cur_s7",
            "cur_s7#2",
            "label printer geeft een foutmelding bij opstarten",
            0.41,
            true,
        );
        let text = format_asked(
            &[one.clone(), two.clone(), three.clone()],
            ASKED_BUDGET_CHARS,
        );
        // The most alike with how it ended; the less alike under it.
        let (full, maybe) = text
            .split_once("Possibly alike too (the request only):\n")
            .unwrap_or_else(|| panic!("{text}"));
        assert!(
            full.contains("It ended: \"De wachtrij stuurde elke opdracht twee keer."),
            "{full}"
        );
        assert!(
            maybe.contains(
                "session s2: \"label printer wachtrij loopt vast na tien stuks\". Turn: turn-b."
            ),
            "{maybe}"
        );
        assert!(
            maybe.contains("chat cur_s7: \"label printer geeft een foutmelding bij opstarten\"."),
            "{maybe}"
        );
        assert!(!text.contains("De wachtrij is geleegd."), "{text}");
        assert!(text.chars().count() <= ASKED_BUDGET_CHARS);
        // Nothing alike enough to give in full: the first line says so.
        let text = format_asked(&[two, three], ASKED_BUDGET_CHARS);
        assert!(
            text.starts_with("Possibly asked before in other chats"),
            "{text}"
        );
        assert!(!text.contains("It ended"), "{text}");
    }

    #[test]
    fn the_less_alike_are_named_beside_the_most_alike_and_the_least_are_not() {
        let likes = [0.7, 0.6, 0.55, 0.52, 0.48, 0.44, 0.42, 0.41, 0.3];
        let kept: Vec<Asked> = likes
            .iter()
            .enumerate()
            .map(|(i, like)| {
                asked(
                    &format!("s{i}"),
                    &format!("turn-{i}"),
                    &format!("label printer vraag nummer {i} over de wachtrij"),
                    *like,
                    false,
                )
            })
            .collect();
        let picked = pick(kept, Vec::new(), ASKED_ITEMS, &|_| false);
        let ids: Vec<&str> = picked.iter().map(|a| a.id.as_str()).collect();
        // Three in full, three named; the fourth of each is left, and a
        // request this little alike counts only with a subject.
        assert_eq!(
            ids,
            ["turn-0", "turn-1", "turn-2", "turn-4", "turn-5", "turn-6"]
        );
        assert_eq!(picked.iter().filter(|a| a.sure()).count(), 3);
    }

    #[test]
    fn a_request_is_weighed_without_the_fixed_sentences_of_the_prompt() {
        let fixed = "Werk de lijst af zoals die is opgesteld.";
        let mut q = question_of(&[("export", 5.0), ("factuur", 5.0), ("spreadsheet", 4.0)]);
        q.fixed = vec![phrase_of(fixed).unwrap()];
        let request = format!("{fixed} Maak de export van elke factuur naar een spreadsheet.");
        let (like, _) = q.like(&request).expect("alike");
        // The same request without the sentence is as alike.
        let (bare, _) = q
            .like("Maak de export van elke factuur naar een spreadsheet.")
            .expect("alike");
        assert!((like - bare).abs() < 1e-9, "{like} {bare}");
        // A sentence of fewer than five words is never a fixed text.
        assert!(phrase_of("Werk de lijst af.").is_none());
    }

    #[test]
    fn a_chat_gets_a_block_once_also_under_the_id_of_its_host() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 1_800_000_000_000;
        let prompt = "de label printer drukt dubbel";
        let given = vec![asked(
            "s1",
            "turn-a",
            "label printer drukt dubbel af",
            0.6,
            false,
        )];
        assert!(matches!(
            begin(root, "host-1", prompt, now),
            Begin::Look { .. }
        ));
        finish(root, "host-1", prompt, now, &given, "the block", &[]);
        // The same prompt in the same chat: the same block.
        assert_eq!(
            begin(root, "host-1", prompt, now + 1_000),
            Begin::Again("the block".into())
        );
        // The agent's own preflight a moment later, under ax's id: given already.
        assert_eq!(begin(root, "axs_1", prompt, now + 2_000), Begin::Given);
        // Its next prompt knows what it got and the id of its host.
        match begin(root, "axs_1", "en de wachtrij dan", now + 60_000) {
            Begin::Look { shown, aliases } => {
                assert!(shown.contains("turn-a"));
                assert_eq!(aliases, vec!["host-1".to_string()]);
            }
            other => panic!("{other:?}"),
        }
    }
}
