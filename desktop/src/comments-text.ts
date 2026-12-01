// Export Comments… (comments.ts): its words and the paper size, apart so the tests can load them.

/** Where US Letter is the paper size (else A4). */
const LETTER = ['US', 'CA', 'MX', 'PH', 'CL', 'CO', 'VE', 'PR', 'GT', 'CR', 'PA', 'DO', 'SV', 'NI'];
export function letterPaper(lang = navigator.language): boolean {
  const region = (lang.split(/[-_]/)[1] || '').toUpperCase();
  return LETTER.includes(region);
}

export function summaryLine(p: { comments: number; not_located: number }): string {
  let s = p.comments === 1 ? '1 highlight' : `${p.comments} highlights`;
  if (p.not_located > 0) s += ` · ${p.not_located} not found in the PDF (shown with their section)`;
  return s;
}
