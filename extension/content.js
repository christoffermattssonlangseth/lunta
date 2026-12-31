// Lunta extension: finds a paper's metadata on article pages and shows a small panel to save it.

// What the page's tags say, made fit to save when Lunta can't look the paper up (pure: tests in
// apple/citations-tests/extension-pagemeta.test.js). `var`: the script may be injected again.
// eslint-disable-next-line no-var
var luntaPageMeta = (() => {
  const MONTHS = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
  const month = (w) => { const i = MONTHS.indexOf(String(w || "").slice(0, 3).toLowerCase()); return i < 0 ? 0 : i + 1; };
  const two = (n) => String(n).padStart(2, "0");
  const ymd = (y, m, d) => (!y ? "" : !m ? `${y}` : !d || d > 31 ? `${y}-${two(m)}` : `${y}-${two(m)}-${two(d)}`);
  // "2021/01/01", "2022-01-12T…", "2022 Jan 12", "2022 Jan", "May 15, 2023", "15 May 2023", "2023": as ISO; "" when unreadable
  function isoDate(s) {
    s = String(s || "").trim();
    let m;
    if ((m = s.match(/^(\d{4})\s+([A-Za-z]{3,9})\.?(?:\s+(\d{1,2}))?\b/)) && month(m[2])) return ymd(m[1], month(m[2]), +m[3] || 0);
    if ((m = s.match(/^(\d{4})(?:[-/.](\d{1,2})(?:[-/.](\d{1,2}))?)?(?:$|[T\s])/))) return ymd(m[1], +m[2] || 0, +m[3] || 0);
    if ((m = s.match(/\b([A-Za-z]{3,9})\.?\s+(\d{1,2})(?:st|nd|rd|th)?,?\s+(\d{4})\b/)) && month(m[1])) return ymd(m[3], month(m[1]), +m[2]);
    if ((m = s.match(/\b(\d{1,2})(?:st|nd|rd|th)?\.?\s+([A-Za-z]{3,9})\.?,?\s+(\d{4})\b/)) && month(m[2])) return ymd(m[3], month(m[2]), +m[1]);
    if ((m = s.match(/\b([A-Za-z]{3,9})\.?\s+(\d{4})\b/)) && month(m[1])) return ymd(m[2], month(m[1]), 0);
    if ((m = s.match(/\b(\d{4})\b/))) return m[1];
    return "";
  }
  // The paper's date from its tags: citation_publication_date, unless it is a January 1 that a more
  // precise date contradicts (bioRxiv and medRxiv give "2021/01/01" for every preprint of the year;
  // their citation_date / citation_online_date is the day it was posted).
  function pickDate({ publication = "", date = "", online = "", dc = "" } = {}) {
    const all = [publication, date, online, dc].map(isoDate).filter(Boolean);
    if (!all.length) return "";
    const first = all[0];
    if (/-01-01$/.test(first) || /^\d{4}$/.test(first)) {
      const better = all.find((d) => /^\d{4}-\d{2}-\d{2}$/.test(d) && !/-01-01$/.test(d) && d.slice(0, 4) >= first.slice(0, 4));
      if (better) return better;
    }
    return first;
  }
  // An abstract tag with markup in it ("<p>…</p>", escaped or not), as plain text.
  function plainText(s) {
    const ent = (t) => t.replace(/&(amp|lt|gt|quot|#39|apos|nbsp);/g, (_, e) => ({ amp: "&", lt: "<", gt: ">", quot: '"', "#39": "'", apos: "'", nbsp: " " })[e])
      .replace(/&#(\d+);/g, (_, n) => String.fromCodePoint(+n)).replace(/&#x([0-9a-f]+);/gi, (_, n) => String.fromCodePoint(parseInt(n, 16)));
    const tags = (t) => t.replace(/<\/?[A-Za-z][A-Za-z0-9:-]*(?:\s[^<>]*)?\/?>/g, " ");
    return tags(ent(tags(String(s || "")))).replace(/\s+/g, " ").replace(/ ([.,;:?!)\]])/g, "$1").trim();
  }
  return { isoDate, pickDate, plainText };
})();

// Search result pages (PubMed, Google Scholar): each result's details as the page shows them, to save
// several at once (pure: tests in apple/citations-tests/extension-results.test.js, with saved pages).
// Only plain class selectors and getAttribute, so the tests' small DOM does too.
// eslint-disable-next-line no-var
var luntaResults = (() => {
  const text = (el) => (el ? String(el.textContent || "").replace(/[\s\u00a0]+/g, " ").trim() : "");
  const DOI = /\b(10\.\d{4,9}\/[^\s"<>?#&]+)/i;
  // (bioRxiv's and medRxiv's links add the version, "…000001v1", and ".full" or ".full.pdf")
  const cleanDoi = (d) => {
    d = d.replace(/[.,;\]]+$/, "").replace(/\/$/, "").replace(/\/(full|fulltext|abstract|pdf|epdf|pdfdirect|html|meta)$/i, "");
    while (d.endsWith(")") && d.split(")").length > d.split("(").length) d = d.slice(0, -1);
    return /^10\.1101\//.test(d) ? d.replace(/(\.full)?(\.pdf)?$/i, "").replace(/v\d+$/i, "") : d;
  };

  /** "pubmed", "scholar" or "" for the page at `loc` ({hostname, pathname}) with document `doc`. */
  function pageKind(loc, doc) {
    const host = String(loc.hostname || ""), path = String(loc.pathname || "/");
    if (/(^|\.)pubmed\.ncbi\.nlm\.nih\.gov$/i.test(host)) {
      // a search (or a list linked from an article): not an article's own page, whose Similar Articles are results too
      if (/^\/\d{1,9}\/?$/.test(path)) return "";
      return doc.querySelector(".search-results-chunk, .search-results") && doc.querySelector(".full-docsum") ? "pubmed" : "";
    }
    if (/^scholar\.google\.[a-z.]+$/i.test(host) && /^\/scholar\b/.test(path)) return doc.querySelector(".gs_ri") ? "scholar" : "";
    return "";
  }

  // PubMed: "Smith J, Doe A, Lee K." → ["Smith J", "Doe A", "Lee K"]
  function pubmedAuthors(s) {
    return String(s || "").replace(/\.\s*$/, "").split(/,\s*/).map((a) => a.trim()).filter((a) => a && !/^et al\.?$/i.test(a));
  }

  /** PubMed's citation line, "Nature. 2023 Jan 5;613(7942):100-110. doi: 10.1038/x. Epub 2022 Dec 21.": {journal, date, doi}. */
  function pubmedCitation(s) {
    s = String(s || "");
    const m = s.match(/^(.*?)\.\s+(\d{4}(?:\s+[A-Z][a-z]{2}(?:\s+\d{1,2})?)?)\b/);
    const d = s.match(/\bdoi:\s*(10\.\d{4,9}\/\S+)/i);
    return {
      journal: m ? m[1].trim() : "",
      date: m && typeof luntaPageMeta !== "undefined" ? luntaPageMeta.isoDate(m[2]) : m ? m[2] : "",
      doi: d ? cleanDoi(d[1]) : "",
    };
  }

  /** PubMed's results: [{key, el, title, checkbox (PubMed's own, or null), meta {pmid, doi, title, authors, journal, date, url}}]. */
  function pubmed(doc, base) {
    const out = [], seen = new Set();
    doc.querySelectorAll(".full-docsum").forEach((el) => {
      const a = el.querySelector(".docsum-title");
      if (!a) return;
      const pmid = a.getAttribute("data-article-id") || text(el.querySelector(".docsum-pmid")) ||
        ((a.getAttribute("href") || "").match(/^\/?(\d{1,9})\/?/) || [])[1] || "";
      if (!pmid || seen.has(pmid)) return;
      seen.add(pmid);
      const cit = pubmedCitation(text(el.querySelector(".full-journal-citation") || el.querySelector(".docsum-journal-citation")));
      const box = el.querySelector(".search-result-selector");
      out.push({
        key: "pmid:" + pmid, el, titleEl: a, checkbox: box && box.getAttribute("type") === "checkbox" ? box : null,
        meta: {
          pmid, doi: cit.doi, title: text(a).replace(/\.$/, ""),
          authors: pubmedAuthors(text(el.querySelector(".full-authors") || el.querySelector(".docsum-authors"))),
          journal: cit.journal, date: cit.date, url: new URL("/" + pmid + "/", base || "https://pubmed.ncbi.nlm.nih.gov/").href,
        },
      });
    });
    return out;
  }

  /** Scholar's line under a title, "AB Smith, C Doe… - Nature, 2020 - nature.com": {authors, journal, date} (cut-off parts left out). */
  function scholarByline(s) {
    const parts = String(s || "").replace(/\u00a0/g, " ").split(/\s+-\s+/);
    const authors = (parts[0] || "").split(/,\s*/).map((a) => a.trim()).filter((a) => a && !/…|\.\.\./.test(a));
    let journal = "", date = "";
    if (parts.length > 2 || (parts.length === 2 && /\d{4}/.test(parts[1]))) {
      const venue = parts[1];
      const y = venue.match(/(?:^|,\s*)((?:19|20)\d{2})\s*$/);
      if (y) date = y[1];
      journal = venue.replace(/(?:^|,\s*)(?:19|20)\d{2}\s*$/, "").trim();
      if (/…|\.\.\./.test(journal)) journal = "";
    }
    return { authors, journal, date };
  }

  /** Google Scholar's results: [{key, el, titleEl, checkbox: null, meta {doi, title, authors, journal, date, url}}]. */
  function scholar(doc, base) {
    const out = [], seen = new Set();
    doc.querySelectorAll(".gs_ri").forEach((el) => {
      const rt = el.querySelector(".gs_rt");
      if (!rt) return;
      const a = rt.querySelector("a");
      // "[PDF]", "[HTML]", "[CITATION]", "[BOOK]" before the title
      const title = text(rt).replace(/^(\[[A-Z]+\]\s*)+/, "").trim();
      if (!title) return;
      let url = "";
      try { url = a && a.getAttribute("href") ? new URL(a.getAttribute("href"), base || "https://scholar.google.com/").href : ""; } catch (_) { /* none */ }
      let href = url;
      try { href = decodeURIComponent(url); } catch (_) { /* as it is */ }
      const d = href.match(DOI);
      const by = scholarByline(text(el.querySelector(".gs_a")));
      const cid = (el.parentNode && el.parentNode.getAttribute && el.parentNode.getAttribute("data-cid")) || rt.getAttribute("id") || url || title;
      if (seen.has(cid)) return;
      seen.add(cid);
      out.push({ key: "gs:" + cid, el, titleEl: rt, checkbox: null,
        meta: { doi: d ? cleanDoi(d[1]) : "", title, authors: by.authors, journal: by.journal, date: by.date, url } });
    });
    return out;
  }

  function results(kind, doc, base) { return kind === "pubmed" ? pubmed(doc, base) : kind === "scholar" ? scholar(doc, base) : []; }

  // A journal issue, references, etc. Take identifiers from links, never from arbitrary page
  // text. The link can say just "Crossref" or "PDF": use it for display only, not as metadata.
  function doiLinks(doc, base) {
    const found = new Map();
    for (const a of doc.querySelectorAll("a[href]")) {
      const raw = a.getAttribute("href");
      if (!/10(?:\.|%2e)\d{4,9}/i.test(raw)) continue;
      let path;
      try {
        const u = new URL(raw, base);
        if (!/^https?:$/.test(u.protocol)) continue;
        path = decodeURIComponent(u.pathname);
        // Some journals (including PLOS) put the DOI in the query.
        if (!DOI.test(path)) path = u.searchParams.get("doi") || u.searchParams.get("id") || "";
      } catch (_) { continue; }
      const m = path.match(DOI);
      if (!m) continue;
      const doi = cleanDoi(m[1]).replace(/\.pdf$/i, ""), key = "doi:" + doi.toLowerCase();
      if (doi.endsWith("/")) continue;
      const label = text(a);
      const title = label.length >= 16 && !DOI.test(label) ? label : "";
      if (!found.has(key) || (!found.get(key).title && title)) found.set(key, { key, title, meta: { doi } });
    }
    return [...found.values()];
  }

  // Small requests so the line advances even when a lookup or a free PDF takes a while.
  // Never replay a request whose answer was lost. Keep the results of earlier requests.
  const saveGroup = 3;
  async function saveMany(items, send, progress, options = {}) {
    const out = { saved: 0, queued: 0, failed: 0, error: "", stopped: false, ids: {}, errors: {} };
    for (let i = 0; i < items.length; i += saveGroup) {
      const group = items.slice(i, i + saveGroup);
      const meta = group.map((it) => {
        // A deliberately re-ticked match needs the same identifiers used to find it.
        if (it.existing) return { doi: it.meta.doi, pmid: it.meta.pmid, title: it.meta.title };
        if (it.meta.pmid) return { pmid: it.meta.pmid, title: it.meta.title, findPdf: true };
        return { ...it.meta, findPdf: !!it.meta.title };
      });
      if (progress) progress(i, items.length, group.length);
      const r = await send({ type: "saveMany", items: meta, ...options });
      if (r.error || !Array.isArray(r.results) || r.results.length !== group.length) {
        out.error = r.error || "No answer."; out.pair = r.pair; out.stopped = true; break;
      }
      group.forEach((it, k) => {
        const result = r.results[k];
        if (result.queued) out.queued++;
        else if (result.inLibrary) out.saved++;
        else {
          out.failed++;
          out.errors[it.key] = result.error || "No answer.";
          if (!out.error) out.error = out.errors[it.key];
          return;
        }
        out.ids[it.key] = result.id || null;
      });
      if (progress && i + group.length === items.length) progress(items.length, items.length, 0);
    }
    return out;
  }

  /** The line after saving, including partial failures. */
  function summary(r) {
    if (r.stopped && !r.saved && !r.queued) return r.error;
    const parts = [];
    if (r.saved || (!r.queued && !r.failed && !r.stopped)) parts.push(`Saved ${r.saved}`);
    if (r.queued) parts.push(`Sent ${r.queued} to Lunta (open Lunta to add ${r.queued === 1 ? "it" : "them"})`);
    let s = parts.join(", ");
    const sep = s ? ". " : "";
    if (r.failed) s += `${sep}${r.failed} couldn't be saved: ${r.error}`;
    else if (r.stopped) s += `${sep}Stopped: ${r.error}`;
    return s;
  }

  return { pageKind, pubmedAuthors, pubmedCitation, pubmed, scholarByline, scholar, results, doiLinks, saveMany, summary };
})();
if (typeof module !== "undefined" && module.exports) module.exports = { ...luntaPageMeta, ...luntaResults };

(() => {
  if (typeof window === "undefined" || window.top !== window || document.getElementById("lunta-ext-root")) return;

  // entities a page escaped twice (bioRxiv: content="H&amp;amp;E" reads as "H&amp;E")
  const unescape = (t) => t.replace(/&(amp|lt|gt|quot|#39|apos);/g, (_, e) => ({ amp: "&", lt: "<", gt: ">", quot: '"', "#39": "'", apos: "'" })[e]);
  const meta = (...names) => {
    for (const n of names) {
      const el = document.querySelector(`meta[name="${n}" i], meta[property="${n}" i]`);
      if (el && el.content && el.content.trim()) return unescape(el.content.trim());
    }
    return "";
  };
  const metas = (n) => [...document.querySelectorAll(`meta[name="${n}" i]`)].map((m) => unescape(m.content.trim())).filter(Boolean);
  // requests the page itself would make (its PDF, figures, table pages), with the reader's access:
  // in Firefox a content script's own fetch isn't the page's, content.fetch is
  // eslint-disable-next-line no-undef
  const pageFetch = typeof content !== "undefined" && content && typeof content.fetch === "function" ? content.fetch.bind(content) : fetch;
  const DOI_RE = /10\.\d{4,9}\/[^\s"<>?#&]+/i;
  // the logo drawn inline: Safari can refuse to load the extension's own image files into some pages
  // (a broken-image box on bioRxiv), and an inline SVG loads nothing
  const LOGO = `<svg viewBox="0 0 48 48" aria-hidden="true"><rect width="48" height="48" rx="9" fill="#1f4f60"/>
    <path d="M14 8h15l7 7v25H14z" fill="#f7f4ec"/><path d="M29 8v7h7z" fill="#d9d4c7"/>
    <path d="M18 10v28" stroke="#d9822b" stroke-width="1.2"/><circle cx="18" cy="23" r="1.6" fill="#d9822b"/>
    <path d="M21 17h11M21 20h11M21 28h11M21 31h9" stroke="#9fb3bb" stroke-width="1.4"/>
    <rect x="20.5" y="22.6" width="12" height="2.8" rx=".6" fill="#f0a64a"/></svg>`;

  // Lunta's link to a paper (iPhone and iPad open it; elsewhere the app opens the paper itself).
  // Made only when clicked: a paper's library id is never in the page, where its own scripts could
  // read it (the panels' shadow roots are closed for the same reason).
  const openLink = (id) => "lunta://open?id=" + encodeURIComponent(id);

  // This browser isn't paired with the Lunta app (background.js, pairing.js): a button that opens
  // the pairing page, and the error with it. `cls`: the panel's own button class.
  function pairButton(cls) {
    const b = document.createElement("button");
    b.className = cls || "btn";
    b.textContent = "Pair with Lunta";
    b.title = "Lunta asks each browser to pair once, so only this extension can reach your library";
    b.onclick = () => {
      try { chrome.runtime.sendMessage({ type: "pairOpen" }, () => void chrome.runtime.lastError); } catch (_) { /* reload the page */ }
    };
    return b;
  }

  // When the extension is updated or restarted (e.g. Lunta for Mac was updated), the Lunta box already on
  // an open page is cut off from it: messages fail or never get an answer, and its icon no longer
  // loads. Say so instead of "Checking…" for ever.
  const STALE = "Lunta was updated or restarted since this page was opened. Reload the page.";
  const send = (msg) =>
    new Promise((resolve) => {
      let done = false;
      const finish = (r) => { if (!done) { done = true; resolve(r); } };
      // Local checks are quick. Saving and the full text can take minutes.
      if (["status", "lookup", "saveOptions"].includes(msg.type)) setTimeout(() => finish({ error: STALE, stale: true }), 15000);
      try {
        if (!chrome.runtime || !chrome.runtime.id) return finish({ error: STALE, stale: true });
        chrome.runtime.sendMessage(msg, (r) => finish(r || { error: chrome.runtime.lastError?.message || STALE }));
      } catch (e) {
        finish({ error: STALE, stale: true });
      }
    });

  // The article and list panels share the browser's last folder. Keep all library data inside
  // the closed shadow root, and load the choices only when the panel opens.
  const fieldStyle = `
    .fields { border: 0; padding: 0; margin: 8px 0; min-width: 0; }
    .fields select, .fields input, .fields textarea { font: inherit; color: inherit; background: transparent; padding: 5px 7px;
      border: 1px solid #9997; border-radius: 7px; display: block; box-sizing: border-box; width: 100%; margin-top: 5px; }
    .fields textarea { resize: vertical; }
    .chips { display: flex; flex-wrap: wrap; gap: 4px; }
    .chip { font: inherit; font-size: 12px; color: inherit; background: #6699aa33; border: 0; border-radius: 12px;
      margin-top: 4px; cursor: pointer; padding: 3px 8px; overflow-wrap: anywhere; }
    .options .hint { margin-top: 5px; font-size: 12px; }
    @media (prefers-color-scheme: dark) { .fields { color-scheme: dark; } }
  `;

  function saveFields(el, send, single) {
    el.innerHTML = `<style>${fieldStyle}</style>
      <fieldset class="fields" disabled>
        <select aria-label="Folder"><option value="">Library</option></select>
        <div class="chips"></div>
        <input aria-label="Tags" placeholder="Tags · Enter or comma to add" list="tag-names" autocomplete="off">
        <datalist id="tag-names"></datalist>
        ${single ? '<textarea rows="2" placeholder="Add a note…" aria-label="Note"></textarea>' : ""}
      </fieldset><div class="hint"></div>`;
    const $ = (q) => el.querySelector(q);
    const select = $("select"), input = $("input"), chips = $(".chips"), note = $("textarea");
    const tags = new Set();
    function addTags() {
      for (const part of (input.value || "").split(",")) {
        const tag = part.trim().replace(/^#+/, "").trim();
        if (!tag || tags.has(tag)) continue;
        tags.add(tag);
        const b = document.createElement("button");
        b.className = "chip"; b.type = "button"; b.textContent = tag + " ×";
        b.setAttribute("aria-label", "Remove " + tag);
        b.onclick = () => { tags.delete(tag); b.remove(); };
        chips.appendChild(b);
      }
      input.value = "";
    }
    input.onkeydown = (e) => {
      if (!e.isComposing && (e.key === "Enter" || e.key === ",")) { e.preventDefault(); addTags(); }
    };
    input.onchange = addTags;
    select.onchange = async () => {
      try { await chrome.storage.local.set({ luntaLastFolder: select.value }); } catch (_) { /* storage unavailable */ }
    };
    let loading, ready = false;
    async function load() {
      $(".fields").disabled = true;
      const r = await send({ type: "saveOptions" });
      if (!Array.isArray(r.folders) || !Array.isArray(r.tags)) {
        ready = false;
        $(".fields").hidden = true;
        $(".hint").textContent = r.pair ? "" : "Open or update Lunta to choose a folder and tags.";
        return;
      }
      let last = "";
      try { last = (await chrome.storage.local.get("luntaLastFolder")).luntaLastFolder; } catch (_) { /* Library */ }
      select.innerHTML = '<option value="">Library</option>';
      for (const f of r.folders) {
        const option = document.createElement("option");
        option.value = f.id; option.textContent = f.path;
        select.appendChild(option);
      }
      select.value = r.folders.some((f) => f.id === last) ? last : "";
      $("datalist").innerHTML = "";
      for (const tag of r.tags) {
        const option = document.createElement("option");
        option.value = tag;
        $("datalist").appendChild(option);
      }
      $(".hint").textContent = "";
      $(".fields").hidden = false;
      $(".fields").disabled = false;
      ready = true;
    }
    return {
      load() {
        if (!loading) loading = load().finally(() => { loading = null; });
        return loading;
      },
      async values() {
        if (loading) await loading;
        if (!ready) return {};
        addTags();
        const out = {};
        if (select.value) out.folder = select.value;
        if (tags.size) out.tags = [...tags];
        if (note && note.value && note.value.trim()) out.note = note.value.trim();
        return out;
      },
      disable(on) { $(".fields").disabled = on || !ready; },
      clear() { if (note) note.value = ""; tags.clear(); chips.innerHTML = ""; },
    };
  }

  // A web page or blog post (no DOI, no citation details): a small panel, opened from the
  // toolbar button, that saves the page as a web page. Lunta reads its title, authors, date and
  // site from the page as shown (also what scripts put in it) and makes the reading view from it.
  function webPagePanel(launcher) {
    let shown = null;
    const pageTitle = meta("og:title", "twitter:title") || document.title || location.href;
    function togglePage() {
      if (shown) { shown.classList.toggle("open"); return; }
      shown = build();
    }
    if (launcher) launcher.onclick = togglePage;
    else chrome.runtime.onMessage.addListener((m) => { if (m.type === "togglePanel") togglePage(); });
    function build() {
      const host = document.createElement("div");
      host.id = launcher ? "lunta-ext-webpage" : "lunta-ext-root";
      const root = host.attachShadow({ mode: "closed" });
      root.innerHTML = `
        <style>
          :host { all: initial; }
          .card { position: fixed; right: 16px; top: 16px; z-index: 2147483647; width: 260px; background: #fff; color: #1d1d1f;
                  border-radius: 14px; box-shadow: 0 10px 34px rgba(16,40,50,.25); padding: 14px; display: none;
                  font: 13px/1.35 -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; }
          .card.open { display: block; }
          .brand { display: flex; justify-content: space-between; font-weight: 650; color: #173e4c; margin-bottom: 8px; }
          .x { all: unset; cursor: pointer; color: #8e8e93; }
          .t { font-weight: 600; margin-bottom: 4px; display: -webkit-box; -webkit-line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; }
          .sub { color: #6e6e73; font-size: 12px; margin-bottom: 10px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
          button.btn { all: unset; cursor: pointer; padding: 6px 11px; border-radius: 8px; font-weight: 600; background: #2a6478; color: #fff;
                       display: block; text-align: center; }
          button.btn[disabled] { opacity: .5; cursor: default; }
          .msg { font-size: 12px; margin-top: 8px; color: #3a3a3c; } .msg:empty { display: none; } .msg.err { color: #b3261e; }
          a.open { color: #2a6478; font-weight: 600; text-decoration: none; }
          @media (prefers-color-scheme: dark) { .card { background: #2a2a2c; color: #eee; } .brand { color: #9ec9d8; } .msg { color: #c7c7cc; } a.open { color: #9ec9d8; } }
        </style>
        <div class="card open">
          <div class="brand"><span>Lunta · Web page</span><button class="x" title="Close">✕</button></div>
          <div class="t"></div><div class="sub"></div>
          <div class="act"><button class="btn">Save as web page</button></div>
          <div class="msg"></div>
        </div>`;
      const $ = (q) => root.querySelector(q);
      $(".t").textContent = pageTitle;
      $(".sub").textContent = location.hostname.replace(/^www\./, "");
      $(".x").onclick = () => $(".card").classList.remove("open");
      const say = (t, err) => { $(".msg").textContent = t || ""; $(".msg").className = "msg" + (err ? " err" : ""); };
      const inLibrary = (r) => {
        const act = $(".act");
        act.innerHTML = "";
        if (r.queued) { const a = document.createElement("a"); a.className = "open"; a.href = "lunta://safari"; a.textContent = "✓ Sent · Open Lunta"; act.appendChild(a); return; }
        const a = document.createElement("a");
        a.className = "open"; a.href = "#"; a.textContent = "✓ In library · Open";
        a.addEventListener("click", async (ev) => {
          ev.preventDefault();
          const o = await send({ type: "open", id: r.id });
          if (o && o.link) location.href = openLink(r.id); else if (o && o.error) say(o.error, true);
        });
        act.appendChild(a);
      };
      $(".btn").onclick = async () => {
        const b = $(".btn");
        b.disabled = true; b.textContent = "Saving…";
        say("Lunta is reading the page…");
        const html = "<!DOCTYPE html>\n" + document.documentElement.outerHTML.replace(/<div id="lunta-ext-root"><\/div>/, "");
        const r = await send({ type: "saveWebPage", url: location.href, title: pageTitle, html });
        if (r.error) { b.disabled = false; b.textContent = "Save as web page"; say(r.error, true); if (r.pair) $(".act").replaceChildren(pairButton()); return; }
        say(r.message || "");
        if (r.inLibrary || r.queued) inLibrary(r);
      };
      document.documentElement.appendChild(host);
      send({ type: "status", url: location.href, title: pageTitle }).then((r) => {
        if (r && r.inLibrary) { inLibrary(r); say("Saved in Lunta."); }
        else if (r && r.pair) { say(r.error, true); $(".act").replaceChildren(pairButton()); }
        else if (r && r.error) say(r.stale ? r.error : "Lunta isn't running. Open it, then try again.", true);
      });
      return $(".card");
    }
  }

  // PubMed and Scholar keep their on-page ticks and Open links. On article pages with a
  // reference list the button lives in the article panel, so saving the article still works.
  function resultsPanel(kind, links, trigger) {
    const known = new Map(), picks = new Map(), errors = new Map();
    let items = [], busy = false, checking = false, unreachable = false;
    const host = document.createElement("div");
    host.id = trigger ? "lunta-ext-references" : "lunta-ext-root";
    const root = host.attachShadow({ mode: "closed" });
    root.innerHTML = `
      <style>
        :host { all: initial; }
        .bar { position: fixed; right: 16px; bottom: 16px; z-index: 2147483647; width: min(320px, 100vw - 60px);
               max-height: calc(100vh - 60px); overflow: auto; background: #fff; color: #1d1d1f;
               border-radius: 14px; box-shadow: 0 10px 34px rgba(16,40,50,.25); padding: 12px 14px;
               font: 13px/1.35 -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; }
        :host([hidden]) { display: none; }
        .bar.closed { width: auto; }
        .bar.closed .body { display: none; }
        .brand { display: flex; align-items: center; gap: 8px; font-weight: 650; color: #173e4c; }
        .brand .logo, .brand .logo svg { display: block; width: 20px; height: 20px; }
        .count, .msg { font-size: 12px; margin-top: 8px; } .msg:empty { display: none; }
        .count { color: #6e6e73; } .msg.err, .problem { color: #b3261e; }
        button { font: inherit; color: inherit; background: none; border: 0; cursor: pointer; }
        .x { margin-left: auto; color: #8e8e93; }
        .start { font-weight: 600; }
        .buttons { display: flex; align-items: center; gap: 4px; }
        button.btn { padding: 6px 11px; border-radius: 8px; font-weight: 600; background: #2a6478; color: #fff; }
        .sel { flex: 1; }
        button[disabled] { opacity: .5; cursor: default; }
        .list { margin: 6px 0; max-height: 36vh; overflow-y: auto; }
        .paper { display: flex; gap: 7px; padding: 6px 0; border-top: 1px solid #9994; cursor: pointer; overflow-wrap: anywhere; }
        .paper input { flex: none; align-self: flex-start; margin: 3px 0; accent-color: #2a6478; }
        .paper small { display: block; font-size: 12px; }
        .in { color: #2f885e; font-weight: 600; }
        @media (prefers-color-scheme: dark) {
          .bar { background: #2a2a2c; color: #eee; } .brand { color: #9ec9d8; } .count { color: #a1a1a6; }
          .in { color: #7fd3a8; } .msg.err, .problem { color: #ff998f; }
        }
      </style>
      <div class="bar closed">
        <div class="brand"><span class="logo"></span>Lunta<button class="start"></button><button class="x" title="Close">✕</button></div>
        <div class="body">
          <div class="count"></div>
          <div class="list"></div>
          <div class="options"></div>
          <div class="buttons"><button class="all">All new</button><button class="none">None</button><button class="btn sel" disabled>Save to Lunta</button></div>
          <div class="msg" role="status"></div>
          ${links && !trigger ? '<button class="web">Save as web page…</button>' : ""}
        </div>
      </div>`;
    const $ = (q) => root.querySelector(q);
    $(".logo").innerHTML = LOGO;
    const fields = saveFields($(".options"), send, false);
    if ($(".web")) webPagePanel($(".web"));
    const say = (t, err) => { $(".msg").textContent = t || ""; $(".msg").className = "msg" + (err ? " err" : ""); };
    document.documentElement.appendChild(host);
    const open = () => !host.hidden && !$(".bar").classList.contains("closed");
    function toggle() {
      if (open()) {
        $(".bar").classList.add("closed");
        if (trigger) host.hidden = true;
        return;
      }
      host.hidden = false;
      $(".bar").classList.remove("closed");
      if (busy) return;
      fields.load();
      if (unreachable) { unreachable = false; say(""); }
      draw();
      check();
    }
    $(".start").onclick = toggle;
    $(".x").onclick = () => { host.hidden = true; };
    if (trigger) {
      host.hidden = true;
      trigger.onclick = () => { trigger.closest(".card").classList.remove("open"); toggle(); };
    } else {
      chrome.runtime.onMessage.addListener((m) => { if (m.type === "togglePanel") toggle(); });
    }

    function scan() {
      items = links || luntaResults.results(kind, document, location.href);
      if (!links) for (const it of items) {
        if (!it.checkbox) {
          let box = it.el.querySelector(".lunta-pick");
          if (!box) {
            box = document.createElement("input");
            box.type = "checkbox"; box.className = "lunta-pick";
            box.title = "Select for Lunta"; box.setAttribute("aria-label", box.title);
            box.style.cssText = "margin:0 6px 0 0;vertical-align:middle;accent-color:#2a6478;cursor:pointer";
            it.titleEl.insertBefore(box, it.titleEl.firstChild);
          }
          it.checkbox = box;
        }
        mark(it);
      }
      const label = `Save ${items.length} paper${items.length === 1 ? "" : "s"}…`;
      $(".start").textContent = label;
      if (trigger) trigger.textContent = label;
      if (open()) draw();
      if (!links || open()) check();
    }
    // A tick on the page narrows the initial selection. Keep the reader's edits to the
    // panel itself separate from the page (including PubMed's own selection for export).
    function fromPage() {
      picks.clear();
      if (items.some((it) => it.checkbox?.checked)) {
        for (const it of items) picks.set(it.key, !!it.checkbox?.checked && known.get(it.key) === false);
      }
    }
    const selected = () => items.filter((it) => picks.get(it.key));
    function count() {
      const n = selected().length, inLib = items.filter((it) => known.get(it.key)).length;
      $(".count").textContent = `${items.length} result${items.length === 1 ? "" : "s"}` + (inLib ? ` · ${inLib} in your library` : "");
      $(".sel").textContent = n ? `Save to Lunta (${n})` : "Save to Lunta";
      $(".sel").disabled = busy || checking || unreachable || !n;
      $(".all").disabled = $(".none").disabled = busy || checking || unreachable;
    }
    function draw() {
      const list = $(".list");
      const top = list.scrollTop;
      list.innerHTML = "";
      for (const it of items) {
        const label = document.createElement("label"), box = document.createElement("input");
        label.className = "paper";
        box.type = "checkbox"; box.checked = !!picks.get(it.key);
        box.disabled = busy || !known.has(it.key) || known.get(it.key) === null;
        box.onchange = () => { picks.set(it.key, box.checked); count(); };
        label.appendChild(box);
        const title = document.createElement("span");
        title.textContent = it.title || it.meta.title || it.meta.doi || it.meta.pmid;
        if (it.title) title.title = it.meta.doi;
        if (known.get(it.key) || known.get(it.key) === null || errors.has(it.key)) {
          const note = document.createElement("small");
          note.className = errors.has(it.key) ? "problem" : "in";
          note.textContent = errors.get(it.key) || (known.get(it.key) ? "✓ In Lunta" : "✓ Sent to Lunta");
          title.appendChild(note);
        }
        label.appendChild(title);
        list.appendChild(label);
      }
      list.scrollTop = top;
      count();
    }
    // the mark beside a result in the library: in a closed shadow root, without the paper's id
    function mark(it) {
      const id = known.get(it.key);
      if (!id || !it.el || it.el.querySelector(".lunta-in")) return;
      const holder = document.createElement("span");
      holder.className = "lunta-in";
      const b = document.createElement("a");
      b.textContent = "✓ In Lunta";
      b.href = "#";
      b.title = "In your Lunta library: open it";
      b.style.cssText = "margin-left:8px;font:600 12px -apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;color:#2f9e6b;text-decoration:none;white-space:nowrap";
      b.addEventListener("click", async (ev) => {
        ev.preventDefault(); ev.stopPropagation();
        const o = await send({ type: "open", id });
        if (o && o.link) location.href = openLink(id); else if (o && o.error) say(o.error, true);
      });
      holder.attachShadow({ mode: "closed" }).appendChild(b);
      if (kind === "scholar") it.titleEl.appendChild(holder);
      else it.titleEl.parentNode.insertBefore(holder, it.titleEl.nextSibling);
    }
    // Missing key: unchecked by the server. false: new. id: in Lunta. null: queued on iOS.
    async function check() {
      if (checking || unreachable || busy) return;
      checking = true;
      count();
      for (;;) {
        const group = items.filter((it) => !known.has(it.key)).slice(0, 50);
        if (!group.length) break;
        say("Checking your library…");
        const r = await send({ type: "lookup", items: group.map(({ meta: { doi, pmid, title } }) => ({ doi, pmid, title })) });
        if (r.error || !Array.isArray(r.results) || r.results.length !== group.length) {
          unreachable = true;
          say(r.error || "Update Lunta to check these papers.", true);
          if (r.pair) $(".msg").appendChild(pairButton());
          break;
        }
        const pageTicks = items.some((it) => it.checkbox?.checked);
        group.forEach((it, i) => {
          const p = r.results[i];
          known.set(it.key, p.inLibrary ? p.id : p.pendingSave ? null : false);
          picks.set(it.key, known.get(it.key) === false && (!pageTicks || !!it.checkbox?.checked));
          mark(it);
        });
        say("");
        if (open()) draw();
      }
      checking = false;
      count();
    }
    $(".sel").onclick = async () => {
      const list = selected().map((it) => ({ ...it, existing: !!known.get(it.key) }));
      if (busy || checking || unreachable || !list.length) return;
      busy = true;
      errors.clear(); draw();
      const options = await fields.values();
      fields.disable(true);
      const progress = (done, total, n) => {
        if (n) say(`Saving ${done + 1}${n === 1 ? "" : "–" + (done + n)} of ${total}…`);
      };
      const r = await luntaResults.saveMany(list, send, progress, options);
      for (const [key, id] of Object.entries(r.ids)) { known.set(key, id); picks.set(key, false); }
      for (const [key, why] of Object.entries(r.errors)) errors.set(key, why);
      items.forEach(mark);
      busy = false; fields.disable(false); draw();
      say(luntaResults.summary(r), !!(r.failed || r.stopped));
      if (r.pair) { unreachable = true; $(".msg").appendChild(pairButton()); }
      if (items.some((it) => !known.has(it.key))) check();
    };
    $(".all").onclick = () => { for (const it of items) picks.set(it.key, known.get(it.key) === false); draw(); };
    $(".none").onclick = () => { picks.clear(); draw(); };
    if (!links) {
      document.addEventListener("change", (e) => {
        if (!busy && e.target?.type === "checkbox") { fromPage(); if (open()) draw(); }
      }, true);
      // PubMed's Show More and the next page loaded in place.
      let timer;
      new MutationObserver(() => {
        clearTimeout(timer);
        timer = setTimeout(() => {
          const next = luntaResults.results(kind, document, location.href);
          if (next.length !== items.length || next.some((it, i) => it.key !== items[i].key || it.el !== items[i].el)) scan();
        }, 600);
      }).observe(document.body, { childList: true, subtree: true });
    }
    scan();
  }

  function findDoi(scanText) {
    for (const v of [meta("citation_doi"), meta("dc.identifier", "DC.Identifier"), meta("prism.doi"), meta("bepress_citation_doi")]) {
      const m = v && v.match(DOI_RE);
      if (m) return clean(m[0]);
    }
    // (an address with a stray "%" can't be decoded: as it is, rather than no panel at all)
    let href = location.href;
    try { href = decodeURIComponent(href); } catch (_) { /* as it is */ }
    const inUrl = href.match(DOI_RE);
    if (inUrl) return clean(inUrl[0]);
    if (!scanText) return "";
    // a DOI printed in the article header (e.g. "DOI: 10.1519/…"); only the top of the page, not the references
    const head = (document.querySelector("article, main, #content") || document.body).innerText.slice(0, 4000);
    const m = head.match(/doi:?\s*(10\.\d{4,9}\/[^\s"<>]+)/i);
    return m ? clean(m[1]) : "";
  }

  function clean(d) {
    return d.replace(/[.,;)\]]+$/, "").replace(/\/(full|abstract|pdf|epdf)$/i, "").replace(/~.*$/, "");
  }

  // Where the PDF may be, best first: the page's citation_pdf_url, then the page's own Download PDF
  // button (Nature's citation_pdf_url can be a web page while its button has the PDF: "_reference.pdf"),
  // then other PDF links. Saving tries them in turn until one gives a PDF.
  function findPdfUrls() {
    const urls = [];
    const add = (u) => { try { u = new URL(u, location.href).href; if (!urls.includes(u)) urls.push(u); } catch (_) {} };
    // shown on the page (offsetParent is null for links in fixed sidebars too, so not that)
    const visible = (x) => x.getClientRects().length > 0;
    const supplement = (h) => /supplement|MOESM|\/esm\/|_ESM\.|suppl|mmc\d/i.test(h);
    const m = meta("citation_pdf_url");
    if (m) add(m);
    const link = document.querySelector('link[type="application/pdf"]');
    if (link && link.href) add(link.href);
    const all = [...document.querySelectorAll("a[href]")].filter((x) => !supplement(x.getAttribute("href")));
    const links = all.filter(visible);
    // the publisher's own download button (shown or not: some pages show it only in a menu)
    all.filter((x) => x.matches('[data-article-pdf], [data-test="download-pdf"], .c-pdf-download__link, [data-track-action="download pdf"]')
        || /^\s*(download\s+(article\s+)?pdf|view\s+pdf|pdf)\s*$/i.test(x.textContent || ""))
      .forEach((x) => add(x.href));
    links.filter((x) => /\.pdf($|[?#])|\/pdf(\/|$|\?)|\/epdf\//i.test(x.getAttribute("href"))).forEach((x) => add(x.href));
    return urls.slice(0, 4);
  }

  // publishers whose article pages Lunta can read (also when a page lacks citation_* tags)
  // (by platform: Elsevier; Atypon; Springer Nature; Silverchair; others)
  const KNOWN_HOSTS = new RegExp("(^|\\.)(" + [
    "sciencedirect\\.com", "cell\\.com", "thelancet\\.com",
    "nejm\\.org", "science\\.org", "pnas\\.org", "wiley\\.com", "tandfonline\\.com", "sagepub\\.com", "acs\\.org", "ahajournals\\.org",
    "asm\\.org", "annualreviews\\.org", "liebertpub\\.com", "physiology\\.org", "ascopubs\\.org", "atsjournals\\.org",
    "psychiatryonline\\.org", "royalsocietypublishing\\.org", "journals\\.uchicago\\.edu", "rsna\\.org", "ajronline\\.org",
    "healthaffairs\\.org", "neurology\\.org", "embopress\\.org",
    "nature\\.com", "springer\\.com", "biomedcentral\\.com", "springeropen\\.com",
    "jamanetwork\\.com", "oup\\.com", "ashpublications\\.org", "rupress\\.org", "aacrjournals\\.org", "diabetesjournals\\.org",
    "direct\\.mit\\.edu", "geoscienceworld\\.org", "karger\\.com", "portlandpress\\.com", "biologists\\.com", "iwaponline\\.com",
    "publications\\.aap\\.org", "journals\\.aai\\.org",
    "plos\\.org", "elifesciences\\.org", "frontiersin\\.org", "bmj\\.com", "biorxiv\\.org", "medrxiv\\.org", "ncbi\\.nlm\\.nih\\.gov", "mdpi\\.com",
  ].join("|") + ")$", "i");
  const ARTICLE_PATH = /\/(science\/article|article|articles|doi|content|fulltext|fullarticle|full)\b/i;
  const knownArticle = KNOWN_HOSTS.test(location.hostname) && ARTICLE_PATH.test(location.pathname);

  // a PubMed or Google Scholar search: save several results at once
  const resultsKind = luntaResults.pageKind(location, document);
  if (resultsKind) { resultsPanel(resultsKind); return; }

  const links = location.hostname === "docs.google.com" ? [] : luntaResults.doiLinks(document, location.href);
  const multiple = links.length >= 3;
  const doi = findDoi(!multiple || knownArticle || !!meta("citation_title"));
  if (multiple && !doi && !meta("citation_title") && !knownArticle) { resultsPanel("doi", links); return; }
  const title = meta("citation_title", "dc.title", "og:title") || "";
  // not an article page: a web page or blog post, saved as one when the toolbar button is clicked
  if (!doi && !meta("citation_title") && !knownArticle) { if (/^https?:$/.test(location.protocol) && location.hostname !== "docs.google.com") webPagePanel(); return; }

  // PubMed and PMC: the article's ids (PubMed has no PDF of its own; Lunta finds a free one from these)
  // and the journal's page from PubMed's "Full text links" (for papers that aren't free)
  const onPubMed = /(^|\.)pubmed\.ncbi\.nlm\.nih\.gov$/i.test(location.hostname);
  const pmid = meta("citation_pmid") || (onPubMed && (location.pathname.match(/^\/(\d{1,9})\/?$/) || [])[1]) || "";
  const pmcid = (() => {
    const m = meta("citation_pmcid");
    if (m) return /^PMC/i.test(m) ? m.toUpperCase() : "PMC" + m;
    const here = location.href.match(/\/(?:pmc\/)?articles\/(PMC\d+)/i);
    if (here) return here[1].toUpperCase();
    if (!onPubMed) return "";
    const a = [...document.querySelectorAll("a[href]")].map((x) => x.href.match(/ncbi\.nlm\.nih\.gov\/(?:pmc\/)?articles\/(PMC\d+)/i)).find(Boolean);
    return a ? a[1].toUpperCase() : "";
  })();
  const journalUrl = (() => {
    if (!onPubMed) return "";
    const a = [...document.querySelectorAll(".full-text-links-list a[href], .full-text-links a[href]")]
      .find((x) => /^https?:/i.test(x.href) && !/ncbi\.nlm\.nih\.gov/i.test(x.href));
    return a ? a.href : (doi ? "https://doi.org/" + doi : "");
  })();

  // arXiv's pages have no DOI tag: the arXiv id, so Lunta looks the paper up on arXiv
  const arxiv = meta("citation_arxiv_id") || (/(^|\.)arxiv\.org$/i.test(location.hostname) && (location.pathname.match(/^\/(?:abs|pdf|html)\/(\d{4}\.\d{4,5})/) || [])[1]) || "";

  const info = {
    doi,
    pmid,
    pmcid,
    arxiv,
    title,
    authors: metas("citation_author"),
    journal: meta("citation_journal_title", "prism.publicationName"),
    date: luntaPageMeta.pickDate({ publication: meta("citation_publication_date"), date: meta("citation_date"),
                                   online: meta("citation_online_date"), dc: meta("dc.date", "prism.publicationDate") }),
    abstract: luntaPageMeta.plainText(meta("citation_abstract", "dc.description", "description")),
    url: location.href,
  };
  const pdfUrls = findPdfUrls();
  const pdfUrl = pdfUrls[0] || "";

  // ---- panel (shadow DOM keeps the page's CSS out) ----
  const host = document.createElement("div");
  host.id = "lunta-ext-root";
  const root = host.attachShadow({ mode: "closed" });
  root.innerHTML = `
    <style>
      :host { all: initial; }
      .wrap { position: fixed; right: 16px; top: 38%; z-index: 2147483647; font: 13px/1.35 -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; }
      .tab { width: 44px; height: 44px; border-radius: 12px; background: #fff; box-shadow: 0 4px 18px rgba(16,40,50,.22);
             display: grid; place-items: center; cursor: pointer; position: relative; border: 0; padding: 0; }
      .tab .logo, .tab .logo svg { display: block; width: 30px; height: 30px; }
      .dot { position: absolute; right: -3px; top: -3px; width: 12px; height: 12px; border-radius: 50%; border: 2px solid #fff; background: #b7c2c6; }
      .dot.in { background: #2f9e6b; }
      .card { position: absolute; right: 54px; top: max(-34vh, -140px); width: min(260px, 100vw - 106px);
              max-height: calc(60vh + min(34vh, 140px) - 36px); overflow: auto; background: #fff; color: #1d1d1f; border-radius: 14px;
              box-shadow: 0 10px 34px rgba(16,40,50,.25); padding: 14px; display: none; }
      .card.open { display: block; }
      .brand { display: flex; align-items: center; gap: 8px; font-weight: 650; color: #173e4c; margin-bottom: 8px; }
      .brand .logo, .brand .logo svg { display: block; width: 20px; height: 20px; }
      .t { font-weight: 600; margin-bottom: 4px; display: -webkit-box; -webkit-line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; }
      .sub { color: #6e6e73; font-size: 12px; margin-bottom: 10px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
      .row { display: flex; align-items: center; justify-content: space-between; padding: 7px 0; border-top: 1px solid #eee; gap: 8px; }
      .ok { color: #2f9e6b; font-weight: 600; }
      .muted { color: #8e8e93; }
      button.btn { all: unset; cursor: pointer; padding: 5px 11px; border-radius: 8px; font-weight: 600; background: #2a6478; color: #fff; }
      button.btn.alt { background: #f2ece4; color: #8a4b22; }
      button.btn[disabled] { opacity: .5; cursor: default; }
      .err { color: #b3261e; font-size: 12px; margin-top: 6px; }
      .ftmsg { color: #3a3a3c; font-size: 12px; line-height: 1.35; margin-top: 2px; }
      .ftmsg:empty { display: none; }
      .ft { flex: 1; } button.btn.wide { display: block; width: 100%; box-sizing: border-box; text-align: center; }
      .ftmsg.ok { color: #2f7d58; } .ftmsg.warn { color: #8a4b22; }
      a.open { color: #2a6478; font-weight: 600; text-decoration: none; }
      @media (prefers-color-scheme: dark) {
        .card, .tab { background: #2a2a2c; color: #eee; } .dot { border-color: #2a2a2c; } .row { border-color: #3a3a3c; }
        .brand { color: #9ec9d8; } button.btn.alt { background: #3d3127; color: #f2b45a; } a.open { color: #9ec9d8; }
        .ftmsg { color: #c7c7cc; } .ftmsg.ok { color: #7fd3a8; } .ftmsg.warn { color: #f2b45a; }
      }
    </style>
    <div class="wrap">
      <button class="tab" title="Lunta"><span class="logo"></span><span class="dot"></span></button>
      <div class="card">
        <div class="brand"><span class="logo"></span>Lunta</div>
        <div class="t"></div>
        <div class="sub"></div>
        <div class="options"></div>
        <div class="row"><span>Library</span><span class="lib muted">Checking…</span></div>
        <div class="filing"></div>
        <div class="saved ok" role="status"></div>
        <div class="row"><span>PDF</span><span class="pdf muted">–</span></div>
        <div class="row"><span class="ft"></span></div>
        <div class="ftmsg"></div>
        ${multiple ? '<div class="row"><button class="btn alt wide references"></button></div>' : ""}
        <div class="err"></div>
      </div>
    </div>`;
  const logo = LOGO;
  root.querySelectorAll(".logo").forEach((l) => (l.innerHTML = logo));
  const $ = (s) => root.querySelector(s);
  $(".t").textContent = title || doi;
  $(".sub").textContent = [info.journal, doi && "doi:" + doi].filter(Boolean).join(" · ");
  const fields = saveFields($(".options"), send, true);
  if (multiple) resultsPanel("doi", links, $(".references"));
  function toggle() {
    $(".card").classList.toggle("open");
    if (!$(".card").classList.contains("open")) return;
    if (unreachable) refresh();
    if (!saving) fields.load();
  }
  $(".tab").addEventListener("click", toggle);
  document.documentElement.appendChild(host);

  let state = { inLibrary: false };
  let unreachable = false;
  let ftBusy = false, saving = false;

  function render() {
    $(".dot").classList.toggle("in", !!state.inLibrary);
    const lib = $(".lib");
    lib.innerHTML = "";
    $(".filing").innerHTML = "";
    if (state.inLibrary) {
      const a = document.createElement("a");
      a.className = "open";
      a.href = "#";
      a.textContent = "✓ In library · Open";
      // Mac, Windows, Linux: Lunta opens the paper itself (a lunta:// link makes the browser ask
      // on every site); iPhone and iPad: the link
      a.addEventListener("click", async (ev) => {
        ev.preventDefault();
        const r = await send({ type: "open", id: state.id });
        if (r && r.link) location.href = openLink(state.id);
        else if (r && r.error) showError(r.error);
      });
      lib.className = "lib";
      lib.appendChild(a);
      const file = document.createElement("button");
      file.className = "btn wide";
      file.textContent = "Save folder, tags and note";
      file.onclick = save;
      $(".filing").appendChild(file);
    } else if (state.pendingSave || state.pendingFullText) {
      // Safari on iPhone and iPad: sent, and the Lunta app adds it when it's opened
      lib.className = "lib";
      lib.appendChild(openLunta("✓ Sent · Open Lunta"));
    } else {
      const b = document.createElement("button");
      b.className = "btn";
      b.textContent = "Save to Lunta";
      b.onclick = save;
      lib.className = "lib";
      lib.appendChild(b);
    }
    const pdf = $(".pdf");
    pdf.innerHTML = "";
    if (state.hasPdf) {
      pdf.className = "pdf ok";
      pdf.textContent = "✓ Saved";
    } else if (state.pendingPdf) {
      pdf.className = "pdf ok";
      pdf.textContent = "✓ Sent";
    } else if (pdfUrl) {
      const b = document.createElement("button");
      b.className = "btn alt";
      b.textContent = "Save PDF";
      b.onclick = savePdf;
      pdf.className = "pdf";
      pdf.appendChild(b);
    } else if (state.pdfSearched) {
      // no free copy: the journal's page, where the PDF comes with the reader's own access
      pdf.className = "pdf muted";
      pdf.textContent = "No free PDF";
      if (journalUrl) {
        const a = document.createElement("a");
        a.className = "open"; a.href = journalUrl; a.target = "_blank"; a.rel = "noopener";
        a.textContent = "Journal ↗"; a.title = "Open the article at the journal; the PDF can be saved from there with your access";
        pdf.append(" · ", a);
      }
    } else {
      // no PDF link here (PubMed never has one): Lunta looks for a legal open-access copy
      const b = document.createElement("button");
      b.className = "btn alt";
      b.textContent = "Find PDF";
      b.title = "Look for a free, legal copy (PubMed Central, Europe PMC, the publisher's open-access version)";
      b.onclick = findPdf;
      pdf.className = "pdf";
      pdf.appendChild(b);
    }
    const ft = $(".ft");
    ft.innerHTML = "";
    const b = document.createElement("button");
    b.className = "btn alt wide";
    b.textContent = ftBusy ? "Working…" : "Use this page's full text";
    b.title = "Make the paper's reading view from this page as you see it (with your access), figures included";
    b.disabled = ftBusy;
    b.onclick = useFullText;
    ft.appendChild(b);
    if (saving) root.querySelectorAll("button.btn").forEach((btn) => { if (!btn.classList.contains("references")) btn.disabled = true; });
  }

  // Safari on iPhone and iPad: the work is done in the Lunta app, which this opens
  function openLunta(text) {
    const a = document.createElement("a");
    a.className = "open";
    a.href = "lunta://safari";
    a.textContent = text;
    return a;
  }

  function showError(e) {
    $(".err").textContent = e || "";
  }

  // an answer with an error: said, and Pair with Lunta in place of Save when that is why
  function failed(r) {
    showError(r.error);
    render();
    if (r.pair) { unreachable = true; $(".lib").replaceChildren(pairButton()); }
  }

  // Paired in another tab (or Unpaired in Lunta): asked again when the reader comes back
  addEventListener("focus", () => { if (unreachable && $(".card").classList.contains("open")) { refresh(); fields.load(); } });

  async function refresh() {
    const r = await send({ type: "status", doi, pmid, title });
    unreachable = !!r.error && !r.stale;
    if (r.pair) { $(".lib").replaceChildren(pairButton()); showError(r.error); return; }
    if (r.error) { $(".lib").textContent = r.stale ? "Reload the page" : "App not running"; showError(r.error); return; }
    state = r;
    showError("");
    render();
  }

  // Save PDF and Find PDF can also be the first save. Send the filing choices once,
  // never again with the separate PDF request or when retrying that download.
  async function savePaper(findPdf) {
    if (saving) return false;
    saving = true;
    $(".saved").textContent = "Saving…";
    render();
    const options = await fields.values();
    fields.disable(true);
    const r = await send({ type: "save", meta: { ...info, ...options, findPdf } });
    saving = false;
    fields.disable(false);
    $(".saved").textContent = "";
    if (r.error) { failed(r); return false; }
    fields.clear();
    showError("");
    if (state.inLibrary) $(".saved").textContent = r.queued ? "✓ Sent to Lunta" : "✓ Saved";
    state = { ...r, pdfSearched: findPdf && !r.hasPdf && !r.queued };
    render();
    return true;
  }

  async function save() {
    const existing = state.inLibrary;
    if (await savePaper(!existing && !pdfUrl) && !existing && !state.hasPdf && pdfUrl) savePdf();
  }

  async function findPdf() {
    if (!state.inLibrary || !state.id) { await savePaper(true); return; }
    const b = $(".pdf button");
    if (b) { b.disabled = true; b.textContent = "Looking…"; }
    const r = await send({ type: "findPdf", id: state.id, meta: info });
    if (r.error) { failed(r); return; }
    state = { ...r, pdfSearched: !r.hasPdf && !r.queued };
    showError("");
    render();
  }

  function toBase64(buf) {
    let s = "";
    const bytes = new Uint8Array(buf);
    for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(s);
  }

  async function savePdf() {
    const b = $(".pdf button");
    if (b) { b.disabled = true; b.textContent = "Downloading…"; }
    if (!state.inLibrary && !state.pendingSave && !(await savePaper(false))) return;
    let msg = { type: "savePdf", id: state.id, pdfUrl, pdfUrls, name: (title || "paper").slice(0, 80) + ".pdf", meta: info };
    // fetch from the page first: same-origin requests carry the site's login cookies; each link in turn
    const tried = [];   // what each link gave, for the error message
    const short = (u) => { try { const x = new URL(u); return x.pathname.split("/").pop() || x.host; } catch (_) { return u; } };
    for (const u of pdfUrls) {
      try {
        const r = await pageFetch(u, { credentials: "include" });
        const buf = await r.arrayBuffer();
        const head = new Uint8Array(buf.slice(0, 4));
        if (r.ok && head[0] === 0x25 && head[1] === 0x50 && head[2] === 0x44 && head[3] === 0x46) {
          msg = { ...msg, base64: toBase64(buf), pdfUrl: undefined, pdfUrls: undefined };
          break;
        }
        tried.push(`${short(u)}: ${r.status} ${(r.headers.get("content-type") || "").split(";")[0] || "?"}${r.redirected ? " via " + short(r.url) : ""}`);
      } catch (e) { tried.push(`${short(u)}: ${e && e.message || "failed"}`); /* cross-origin: the extension tries it */ }
    }
    const r = await send(msg);
    if (r.error) showError(r.error + (tried.length ? " Tried: " + tried.join("; ") + "." : (pdfUrls.length ? "" : " No PDF link found on this page."))); else { state = r; showError(""); }
    render();
  }

  // ---- "Use this page's full text" ----

  function ftMessage(text, kind) {
    const el = $(".ftmsg");
    el.textContent = text || "";
    el.className = "ftmsg" + (kind ? " " + kind : "");
  }

  // words of paragraph text in a document (to tell a full-text page from an abstract page)
  function paragraphWords(doc) {
    let n = 0;
    doc.querySelectorAll("p").forEach((p) => {
      if (p.closest("#lunta-ext-root, nav, header, footer, aside")) return;
      n += (p.textContent || "").split(/\s+/).filter(Boolean).length;
    });
    return n;
  }

  // The page as the server delivered it (before MathJax and other scripts rewrote it): fetched
  // again with the browser's cookies, so the same access applies. Used when it carries the full
  // text the reader is looking at; otherwise the page as shown.
  async function pageHTML() {
    const live = "<!DOCTYPE html>\n" + document.documentElement.outerHTML.replace(/<div id="lunta-ext-root"><\/div>/, "");
    try {
      const r = await pageFetch(location.href, { credentials: "include" });
      const type = r.headers.get("content-type") || "";
      if (r.ok && /html/i.test(type)) {
        const text = await r.text();
        const fetched = new DOMParser().parseFromString(text, "text/html");
        const fw = paragraphWords(fetched), lw = paragraphWords(document);
        if (fw >= 300 && fw >= lw * 0.6) return { html: text, liveHtml: live, source: "as delivered" };
      }
    } catch (_) { /* fall back to the page as shown */ }
    return { html: live, liveHtml: null, source: "as shown" };
  }

  const IMG_EXT = /\.(jpe?g|png|gif|webp|tiff?|svg)(\?|#|$)/i;
  const abs = (u) => { try { return u ? new URL(u, location.href).href : ""; } catch (_) { return ""; } };

  function largestFromSrcset(srcset) {
    if (!srcset) return "";
    let best = "", bestW = -1;
    for (const part of srcset.split(",")) {
      const [u, d] = part.trim().split(/\s+/);
      const w = d ? parseFloat(d) * (d.endsWith("x") ? 1000 : 1) : 0;
      if (u && w > bestW) { best = u; bestW = w; }
    }
    return abs(best);
  }

  // Figure (and equation) images on the page: every address the page uses for each, and the
  // one to download (the high-resolution link when there is one, e.g. ScienceDirect's "_lrg").
  function figureImages() {
    const holders = new Set();
    document.querySelectorAll('figure, [class*="figure"], [class*="Figure"], [id^="fig"], [id^="Fig"], [class*="formula"], [class*="equation"], .fig, .table-wrap')
      .forEach((el) => { if (!el.closest("#lunta-ext-root, nav, header, footer") && el.querySelector("img")) holders.add(el); });
    const out = [], seen = new Set();
    for (const h of holders) {
      // innermost holders only (a figure inside a figure-ish wrapper counts once)
      if ([...holders].some((o) => o !== h && h.contains(o))) continue;
      const hiLinks = [...h.querySelectorAll("a[href]")].map((a) => a.href)
        .filter((u) => /_lrg\.|[-_]large\.|hi-?res|full-?size|\/original\//i.test(u) || IMG_EXT.test(u));
      // a tiny image is an icon, unless it is a lazy-loading placeholder (bioRxiv's 1×1 gif until the
      // figure is scrolled into view) with its real address in data-src / data-srcset
      const lazy = (i) => /^data:/.test(i.currentSrc || i.src || "") || ["data-src", "data-lazy-src", "data-srcset", "data-original"].some((a) => i.getAttribute(a));
      const imgs = [...h.querySelectorAll("img")].filter((i) => !(i.naturalWidth && i.naturalWidth < 24 && !lazy(i)));
      imgs.forEach((img, k) => {
        const urls = [img.currentSrc, img.src, abs(img.getAttribute("src")), abs(img.getAttribute("data-src")),
                      abs(img.getAttribute("data-lazy-src")), largestFromSrcset(img.getAttribute("srcset") || img.getAttribute("data-srcset"))];
        const pic = img.closest("picture");
        if (pic) pic.querySelectorAll("source").forEach((s) => urls.push(largestFromSrcset(s.getAttribute("srcset"))));
        // the plain image file first (bioRxiv's "F1.large.jpg", not its slideshow link "…?carousel=1")
        const plain = hiLinks.filter((u) => IMG_EXT.test(u) && !/carousel|download=/i.test(u));
        const hi = k === 0 ? plain.find((u) => /_lrg\.|large|hi-?res|full|original/i.test(u)) || hiLinks.find((u) => /_lrg\.|large|hi-?res|full|original/i.test(u)) || hiLinks[0] : "";
        if (hi) urls.unshift(hi);
        const list = [...new Set(urls.filter((u) => u && !u.startsWith("data:")))];
        const fetchUrl = hi || largestFromSrcset(img.getAttribute("srcset")) || list[0];
        if (!fetchUrl || seen.has(fetchUrl)) return;
        seen.add(fetchUrl);
        out.push({ urls: list, fetch: fetchUrl });
      });
    }
    return out;
  }

  // Tables the page only links to (Springer Nature: "Full size table" → /articles/…/tables/1):
  // their own pages, fetched with the reader's access (same site), so the reading view has them.
  async function linkedTablePages() {
    const links = new Map();
    document.querySelectorAll('a[data-test="table-link"][href]').forEach((a) => {
      if (!a.closest("#lunta-ext-root")) links.set(a.href, a.getAttribute("href"));
    });
    const out = [];
    for (const [u, raw] of [...links].slice(0, 30)) {
      try {
        const r = await pageFetch(u, { credentials: "include" });
        if (!r.ok || !/html/i.test(r.headers.get("content-type") || "")) continue;
        const text = await r.text();
        if (!/<table[\s>]/i.test(text)) continue;
        out.push({ urls: [...new Set([u, raw])], base64: toBase64(new TextEncoder().encode(text).buffer) });
      } catch (_) { /* that table stays a link */ }
    }
    return out;
  }

  async function useFullText() {
    if (ftBusy) return;
    ftBusy = true;
    showError("");
    render();
    try {
      ftMessage("Reading the page…");
      const page = await pageHTML();
      const images = figureImages();
      let pages = [];
      if (document.querySelector('a[data-test="table-link"]')) {
        ftMessage("Fetching the tables…");
        pages = await linkedTablePages();
      }
      ftMessage(images.length ? `Fetching ${images.length} figure image${images.length === 1 ? "" : "s"}…` : "Sending the page to Lunta…");
      const r = await send({ type: "fullText", url: location.href, doi, title, html: page.html, liveHtml: page.liveHtml, images, pages });
      if (r.error) {
        ftMessage("");
        showError(r.error);
      } else {
        const kind = r.outcome === "kept" ? "warn" : "ok";
        const head = { added: "Added to Lunta.", attached: "Reading view made.", replaced: "Reading view updated.",
                       kept: "Reading view not changed.", unchanged: "Reading view already up to date." }[r.outcome] || "";
        ftMessage(`${head} ${r.message || ""}`.trim(), kind);
        if (r.queued) { $(".ftmsg").append(" ", openLunta("Open Lunta")); }
        if (r.inLibrary || r.queued) { state = r; }
      }
    } catch (e) {
      ftMessage("");
      showError(String(e && e.message || e));
    }
    ftBusy = false;
    render();
  }

  chrome.runtime.onMessage.addListener((m, _sender, sendResponse) => {
    if (m.type === "togglePanel") toggle();
    if (m.type === "fullTextProgress") ftMessage(m.text);
    if (m.type === "fetchImage") {
      // a figure the extension couldn't fetch itself: from the page (same-origin cookies)
      // else as an image element (a site's bot check may refuse a script's request for the file,
      // as bioRxiv's does, but not the browser loading it as an image), its pixels from a canvas
      const viaImage = () => new Promise((resolve) => {
        const img = new Image();
        img.onload = () => {
          try {
            const c = document.createElement("canvas");
            c.width = img.naturalWidth; c.height = img.naturalHeight;
            c.getContext("2d").drawImage(img, 0, 0);
            c.toBlob(async (b) => resolve(b ? { base64: toBase64(await b.arrayBuffer()), type: "image/jpeg" } : { error: "no image" }), "image/jpeg", 0.9);
          } catch (e) { resolve({ error: String(e) }); }   // another site's image: the canvas can't be read
        };
        img.onerror = () => resolve({ error: "image didn't load" });
        img.src = m.url;
      });
      pageFetch(m.url, { credentials: "include" }).then(async (r) => {
        const type = r.headers.get("content-type") || "";
        if (!r.ok || /html/i.test(type)) return sendResponse(await viaImage());
        const buf = await r.arrayBuffer();
        sendResponse({ base64: toBase64(buf), type });
      }).catch(async () => sendResponse(await viaImage()));
      return true;
    }
  });

  refresh();
})();
