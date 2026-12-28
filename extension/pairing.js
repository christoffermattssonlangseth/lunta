// Pairing this browser with the Lunta app (Mac, Windows, Linux), so that only this extension can
// reach the library on 127.0.0.1:47480. Loaded first in the background (background.js and
// gdocs/background-gdocs.js use luntaHeaders); the page that pairs is pair.html.
//
// The user starts it: Pair with Lunta (in the panel, or the page opened after an update) asks the
// app to show a 6-digit code (POST /pair/begin); the code typed here is sent (POST /pair) and the
// app answers with a key, kept in this extension's storage and sent with every request
// (X-Lunta-Key). The app keeps only a digest of it; Unpair (here or in the app) forgets it.
// An app from before pairing (1.4.3 and older) answers 404 to /pair…: it needs no pairing.
// Safari on iPhone and iPad has no server (requests go to the app through the App Group): no pairing.
/* exported luntaHeaders, luntaPairing, luntaNotPaired */
const LUNTA_PAIR_APP = "http://127.0.0.1:47480";
const LUNTA_KEY_ITEM = "luntaKey";

async function luntaKey() {
  try {
    const o = await chrome.storage.local.get(LUNTA_KEY_ITEM);
    return (o && typeof o[LUNTA_KEY_ITEM] === "string") ? o[LUNTA_KEY_ITEM] : "";
  } catch (_) {
    return "";
  }
}

/** Headers for a request to the app: the key once paired (and the old client header, for a Lunta from before pairing). */
async function luntaHeaders(extra) {
  const key = await luntaKey();
  return { ...(extra || {}), "X-Margins-Client": "extension", ...(key ? { "X-Lunta-Key": key } : {}) };
}

const LUNTA_NOT_PAIRED = "This browser isn’t paired with Lunta yet. Click Pair with Lunta, then type the code Lunta shows.";

/** An app's 401 {pair: true}: this browser isn't paired (yet, or any more). */
function luntaNotPaired(status, j) {
  return status === 401 && !!(j && j.pair);
}

function luntaBrowserName(ua) {
  ua = ua || (typeof navigator !== "undefined" ? navigator.userAgent : "");
  if (/Edg\//.test(ua)) return "Edge";
  if (/OPR\//.test(ua)) return "Opera";
  if (/Firefox\//.test(ua)) return "Firefox";
  if (/Chrome\//.test(ua)) return "Chrome";
  if (/Safari\//.test(ua)) return "Safari";
  return "Browser";
}

const luntaPairing = {
  async call(method, path, body) {
    let r;
    try {
      r = await fetch(LUNTA_PAIR_APP + path, {
        method, headers: await luntaHeaders(body ? { "Content-Type": "application/json" } : {}), body: body ? JSON.stringify(body) : undefined,
      });
    } catch (_) {
      return { status: 0, j: {} };
    }
    return { status: r.status, j: await r.json().catch(() => ({})) };
  },

  /** {app: "offline" | "old" | "running", paired} */
  async status() {
    const { status, j } = await this.call("GET", "/pair/status");
    if (status === 0) return { app: "offline", paired: false };
    if (status === 404) return { app: "old", paired: true };   // a Lunta from before pairing: nothing to pair
    if (status !== 200) return { app: "running", paired: false, error: j.error || `Lunta answered ${status}.` };
    return { app: "running", paired: !!j.paired };
  },

  /** Asks the app to show a code. */
  async begin() {
    const { status, j } = await this.call("POST", "/pair/begin", { browser: luntaBrowserName() });
    if (status === 0) throw new Error("Lunta isn’t running. Open the Lunta app and try again.");
    if (status === 404) throw new Error("This version of Lunta doesn’t pair with the extension; it works without pairing. Update Lunta when you can.");
    if (status !== 200) throw new Error(j.error || `Lunta answered ${status}.`);
    return j;
  },

  /** The code the user typed: the key is kept. */
  async finish(code) {
    const { status, j } = await this.call("POST", "/pair", { code: String(code || "").replace(/\D/g, ""), browser: luntaBrowserName() });
    if (status === 0) throw new Error("Lunta isn’t running. Open the Lunta app and try again.");
    if (status !== 200 || !j.key) { const e = new Error(j.error || `Lunta answered ${status}.`); e.kind = j.kind || "code"; throw e; }
    await chrome.storage.local.set({ [LUNTA_KEY_ITEM]: j.key });
    return { paired: true, browser: j.browser || "" };
  },

  /** Unpair: the app forgets this browser's key (if it is running), and so does the extension. */
  async forget() {
    await this.call("POST", "/pair/forget").catch(() => {});
    await chrome.storage.local.remove(LUNTA_KEY_ITEM);
    return { paired: false };
  },

  /** The pairing page, in a tab (the one already open, if there is one). */
  async open() {
    const url = chrome.runtime.getURL("pair.html");
    try {
      const tabs = await chrome.tabs.query({ url });
      if (tabs && tabs[0]) { await chrome.tabs.update(tabs[0].id, { active: true }); return { opened: true }; }
    } catch (_) { /* no tabs permission for the query: open another */ }
    await chrome.tabs.create({ url });
    return { opened: true };
  },
};

if (typeof module !== "undefined") module.exports = { luntaHeaders, luntaPairing, luntaNotPaired, luntaBrowserName, LUNTA_NOT_PAIRED };
