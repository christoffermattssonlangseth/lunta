// Run by Gradle with the same Node version as desktop. These browser modules have no
// runtime dependencies beyond each other. Leave their ES exports and imports intact.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { join } from 'node:path';

const [, , src, out] = process.argv;
mkdirSync(out, { recursive: true });
for (const name of ['pdfhighlights-text', 'pdfhighlights']) {
  const ts = readFileSync(join(src, name + '.ts'), 'utf8');
  writeFileSync(join(out, name + '.js'), stripTypeScriptTypes(ts));
}
