//! Pairing the browser extension with this app, so that only the extension reaches the library on
//! 127.0.0.1:47480 (extension.rs). The same protocol as Lunta for Mac (apple/Mac/ExtensionPairing.swift):
//!
//! - The user starts it: **Pair with Lunta** in the extension (POST /pair/begin asks the app to show
//!   a code) or **Pair Browser Extension…** in the app. The app shows a 6-digit code for 10 minutes.
//! - The extension sends the code the user typed (POST /pair {code, browser}) and gets a key
//!   (64 hex digits, random), kept in the extension's storage. 5 wrong codes and the code is gone.
//! - Every other request carries the key (header X-Lunta-Key). The app keeps only its SHA-256, and
//!   compares in constant time. A request with another browser extension's Origin than the one that
//!   paired is refused (Safari's changes from launch to launch: only its scheme is kept).
//! - After 5 wrong codes the extension can't have another code shown until the user asks for one in
//!   the app (Pair Browser Extension…): a program guessing codes gets 5 tries, not a million.
//! - Unpair (in the app's list, or the extension's pairing page) forgets the key.

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a code shown by the app can be used.
pub const CODE_LIFETIME: Duration = Duration::from_secs(10 * 60);
/// Wrong codes before the code shown is dropped (the user starts again).
pub const MAX_TRIES: u32 = 5;

/// A browser paired with this app (kept in the settings: the key's digest, never the key).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Paired {
    pub id: String,
    /// "Chrome", "Firefox", "Edge", "Safari"…, as the extension says
    pub browser: String,
    /// the extension's Origin when it paired (chrome-extension://…), or "" if it sent none
    #[serde(default)]
    pub origin: String,
    /// SHA-256 of the key, hex
    pub key_hash: String,
    /// seconds since 1970
    pub added: i64,
}

struct Code {
    digits: String,
    browser: String,
    made: Instant,
    tries: u32,
}

/// What the app shows while a code is waiting to be typed.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Shown {
    pub code: String,
    pub browser: String,
    /// seconds left
    pub expires_in: u64,
}

#[derive(Debug, PartialEq)]
pub enum PairError {
    /// no code is being shown (never started, used, or run out)
    NoCode,
    Wrong { left: u32 },
    TooMany,
    /// too many wrong codes before: only the app's Pair Browser Extension… shows a new one
    Locked,
}

impl PairError {
    pub fn message(&self) -> String {
        match self {
            PairError::NoCode => "Lunta isn’t showing a code. Click Show Code in Lunta, then type the code it shows.".into(),
            PairError::Wrong { left } => format!("That isn’t the code Lunta shows. Check it and try again ({left} {} left).", if *left == 1 { "try" } else { "tries" }),
            PairError::TooMany | PairError::Locked => "Too many wrong codes. In Lunta, open Settings › Browser Extension and click Pair Browser Extension… for a new code.".into(),
        }
    }
}

pub struct Pairing {
    paired: Mutex<Vec<Paired>>,
    code: Mutex<Option<Code>>,
    /// set by too many wrong codes, cleared by the user's Pair Browser Extension… in the app
    locked: Mutex<bool>,
    save: Box<dyn Fn(&[Paired]) + Send + Sync>,
}

impl Pairing {
    pub fn new(paired: Vec<Paired>, save: impl Fn(&[Paired]) + Send + Sync + 'static) -> Self {
        Pairing { paired: Mutex::new(paired), code: Mutex::new(None), locked: Mutex::new(false), save: Box::new(save) }
    }

    pub fn list(&self) -> Vec<Paired> {
        self.paired.lock().unwrap().clone()
    }

    /// Shows a code (the one already shown, if it hasn't run out). `by_user`: the app's own button
    /// (always), else the extension's request (not after too many wrong codes).
    pub fn begin(&self, browser: &str, by_user: bool) -> Result<Shown, PairError> {
        let mut locked = self.locked.lock().unwrap();
        if by_user {
            *locked = false;
        } else if *locked {
            return Err(PairError::Locked);
        }
        drop(locked);
        let mut c = self.code.lock().unwrap();
        let fresh = c.as_ref().is_some_and(|c| c.made.elapsed() < CODE_LIFETIME);
        if !fresh {
            *c = Some(Code { digits: new_code(), browser: String::new(), made: Instant::now(), tries: 0 });
        }
        let code = c.as_mut().unwrap();
        if !browser.trim().is_empty() {
            code.browser = clean_name(browser);
        }
        Ok(Shown { code: code.digits.clone(), browser: code.browser.clone(), expires_in: CODE_LIFETIME.saturating_sub(code.made.elapsed()).as_secs() })
    }

    /// The code being shown, if any.
    pub fn shown(&self) -> Option<Shown> {
        let c = self.code.lock().unwrap();
        c.as_ref().filter(|c| c.made.elapsed() < CODE_LIFETIME).map(|c| Shown {
            code: c.digits.clone(),
            browser: c.browser.clone(),
            expires_in: CODE_LIFETIME.saturating_sub(c.made.elapsed()).as_secs(),
        })
    }

    pub fn cancel(&self) {
        *self.code.lock().unwrap() = None;
    }

    /// The code the user typed in the extension: the new key, and the browser as it is listed.
    pub fn finish(&self, typed: &str, browser: &str, origin: &str) -> Result<(String, Paired), PairError> {
        let mut c = self.code.lock().unwrap();
        let Some(code) = c.as_mut().filter(|c| c.made.elapsed() < CODE_LIFETIME) else {
            *c = None;
            return Err(PairError::NoCode);
        };
        let typed: String = typed.chars().filter(|ch| ch.is_ascii_digit()).collect();
        if !same(typed.as_bytes(), code.digits.as_bytes()) {
            code.tries += 1;
            if code.tries >= MAX_TRIES {
                *c = None;
                *self.locked.lock().unwrap() = true;
                return Err(PairError::TooMany);
            }
            return Err(PairError::Wrong { left: MAX_TRIES - code.tries });
        }
        *c = None;
        drop(c);
        let key = new_key();
        let browser = if browser.trim().is_empty() { "Browser".to_string() } else { clean_name(browser) };
        let p = Paired {
            id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(),
            browser,
            origin: if is_extension_origin(origin) { origin.to_string() } else { String::new() },
            key_hash: digest(&key),
            added: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64),
        };
        let mut list = self.paired.lock().unwrap();
        list.push(p.clone());
        (self.save)(&list);
        Ok((key, p))
    }

    /// The pairing a request's key belongs to, if its Origin may use it.
    pub fn check(&self, key: &str, origin: &str) -> Option<Paired> {
        if key.is_empty() {
            return None;
        }
        let h = digest(key);
        let list = self.paired.lock().unwrap();
        // every entry is compared, so the time taken doesn't say which one matched
        let mut found = None;
        for p in list.iter() {
            if same(h.as_bytes(), p.key_hash.as_bytes()) && found.is_none() {
                found = Some(p.clone());
            }
        }
        found.filter(|p| origin_allowed(&p.origin, origin))
    }

    pub fn unpair(&self, id: &str) -> bool {
        let mut list = self.paired.lock().unwrap();
        let before = list.len();
        list.retain(|p| p.id != id);
        if list.len() == before {
            return false;
        }
        (self.save)(&list);
        true
    }
}

pub fn is_extension_origin(o: &str) -> bool {
    ["chrome-extension://", "moz-extension://", "safari-web-extension://"].iter().any(|s| o.starts_with(s) && o.len() > s.len())
}

/// A request's Origin against the one that paired: none sent is fine (the key is what counts);
/// otherwise an extension's, the same one (Safari: the same scheme, its id changes between launches).
pub fn origin_allowed(paired: &str, sent: &str) -> bool {
    if sent.is_empty() {
        return true;
    }
    if !is_extension_origin(sent) {
        return false;
    }
    if paired.is_empty() {
        return true;
    }
    if sent.starts_with("safari-web-extension://") {
        return paired.starts_with("safari-web-extension://");
    }
    sent == paired
}

/// Host must be this computer as the extension calls it (not a name a web page made point here).
pub fn host_allowed(host: Option<&str>, port: u16) -> bool {
    let Some(h) = host.map(str::trim) else { return false };
    let (name, p) = match h.rsplit_once(':') {
        Some((n, p)) => (n, Some(p)),
        None => (h, None),
    };
    (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")) && p.map_or(true, |p| p == port.to_string())
}

fn clean_name(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(40).collect::<String>().trim().to_string()
}

fn random_bytes() -> [u8; 16] {
    *uuid::Uuid::new_v4().as_bytes()
}

fn new_code() -> String {
    let b = random_bytes();
    let n = u64::from_le_bytes(b[..8].try_into().unwrap()) % 1_000_000;
    format!("{n:06}")
}

fn new_key() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

pub fn digest(key: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, key.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Constant-time comparison (for equal lengths; a different length is simply not the same).
pub fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn pairing() -> (Pairing, Arc<Mutex<Vec<Paired>>>) {
        let saved: Arc<Mutex<Vec<Paired>>> = Arc::default();
        let s = saved.clone();
        (Pairing::new(vec![], move |l| *s.lock().unwrap() = l.to_vec()), saved)
    }

    #[test]
    fn pairs_with_the_code_shown_and_checks_the_key() {
        let (p, saved) = pairing();
        assert_eq!(p.finish("123456", "Chrome", ""), Err(PairError::NoCode));
        let shown = p.begin("Chrome", false).unwrap();
        assert_eq!(shown.code.len(), 6);
        assert_eq!(shown.browser, "Chrome");
        // the same code while it is shown
        assert_eq!(p.begin("", false).unwrap().code, shown.code);
        let spaced = format!("{} {}", &shown.code[..3], &shown.code[3..]);
        let (key, paired) = p.finish(&spaced, "Chrome", "chrome-extension://abcdef").unwrap();
        assert_eq!(key.len(), 64);
        assert_eq!(paired.origin, "chrome-extension://abcdef");
        assert_ne!(paired.key_hash, key);
        assert_eq!(saved.lock().unwrap().len(), 1);
        assert!(p.shown().is_none(), "a code is used once");
        assert_eq!(p.finish(&shown.code, "Chrome", ""), Err(PairError::NoCode));
        assert_eq!(p.check(&key, "chrome-extension://abcdef").unwrap().id, paired.id);
        assert_eq!(p.check(&key, "").unwrap().id, paired.id);
        assert!(p.check(&key, "chrome-extension://other").is_none());
        assert!(p.check(&key, "https://evil.example").is_none());
        assert!(p.check("", "").is_none());
        assert!(p.check(&key[1..], "").is_none());
        assert!(p.unpair(&paired.id));
        assert!(p.check(&key, "").is_none());
        assert!(saved.lock().unwrap().is_empty());
    }

    #[test]
    fn wrong_codes_run_out() {
        let (p, _) = pairing();
        let code = p.begin("Firefox", false).unwrap().code;
        let wrong = if code == "000000" { "111111" } else { "000000" };
        for left in (1..MAX_TRIES).rev() {
            assert_eq!(p.finish(wrong, "Firefox", ""), Err(PairError::Wrong { left }));
        }
        assert_eq!(p.finish(wrong, "Firefox", ""), Err(PairError::TooMany));
        assert_eq!(p.finish(&code, "Firefox", ""), Err(PairError::NoCode));
        // the extension can't have another code shown (a program guessing): only the app's button
        assert!(matches!(p.begin("Firefox", false), Err(PairError::Locked)));
        let again = p.begin("", true).unwrap();
        assert_ne!(again.code, "");
        assert!(p.begin("Firefox", false).is_ok());
        assert!(PairError::Wrong { left: 1 }.message().contains("1 try left"));
    }

    #[test]
    fn origins_and_hosts() {
        assert!(origin_allowed("moz-extension://a-b", "moz-extension://a-b"));
        assert!(!origin_allowed("moz-extension://a-b", "moz-extension://c-d"));
        assert!(origin_allowed("safari-web-extension://AAA", "safari-web-extension://BBB"));
        assert!(!origin_allowed("", "null"));
        assert!(!origin_allowed("", "http://127.0.0.1:47480"));
        assert!(origin_allowed("", "chrome-extension://x"));
        assert!(host_allowed(Some("127.0.0.1:47480"), 47480));
        assert!(host_allowed(Some("localhost:47480"), 47480));
        assert!(host_allowed(Some("127.0.0.1"), 47480));
        assert!(!host_allowed(Some("127.0.0.1:47481"), 47480));
        assert!(!host_allowed(Some("evil.example:47480"), 47480));
        assert!(!host_allowed(Some("127.0.0.1.evil.example:47480"), 47480));
        assert!(!host_allowed(None, 47480));
        assert!(same(b"abc", b"abc") && !same(b"abc", b"abd") && !same(b"abc", b"ab"));
    }
}
