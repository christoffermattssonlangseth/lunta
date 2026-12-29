// The details the reading view's title page shows (apple/Shared/TitlePage.swift, generated
// titlepage.js: luntaTitlePage): the library's title, authors, journal, date and DOI as they are
// now, not as they were written into the reading view when it was made. The page draws them
// without changing its text, so highlights and reading places stay where they are. The same
// object as TitlePageDetails.swift and android TitlePage.kt make. No imports: tested on its own.

export interface TitlePageMeta { title: string; authors: string[]; journal: string; date: string; doi: string; }

/** The argument for luntaTitlePage(…): a JS expression (a JSON string literal of the object).
 *  Trimmed, empty author names left out; empty fields stay in as "" (the page then keeps what is
 *  written for them). */
export function titlePageArg(m: TitlePageMeta): string {
  const t = (s: unknown) => (typeof s === 'string' ? s.trim() : '');
  const obj = {
    authors: (Array.isArray(m.authors) ? m.authors : []).map(t).filter(Boolean),
    date: t(m.date),
    doi: t(m.doi),
    journal: t(m.journal),
    title: t(m.title),
  };
  return JSON.stringify(JSON.stringify(obj));
}

/** The line run in the page: does nothing where the script isn't (an older page). */
export function titlePageJS(m: TitlePageMeta): string {
  return `window.luntaTitlePage && luntaTitlePage(${titlePageArg(m)})`;
}
