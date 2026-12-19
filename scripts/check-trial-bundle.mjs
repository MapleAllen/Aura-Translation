import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../build/', import.meta.url));
const files = readdirSync(root, { recursive: true }).filter(name => name.endsWith('.js'));
if (!files.length) throw new Error('Missing frontend build');
const bundle = files.map(file => readFileSync(join(root, file), 'utf8')).join('\n');
const expected = process.argv.includes('--enabled');
for (const command of ['guest_trial_translate', 'get_guest_trial_status', 'show-guest-trial']) {
  if (bundle.includes(command) !== expected) {
    throw new Error('Unexpected guest trial state in production JS for ' + command);
  }
}
if (!bundle.includes('translate_text')) throw new Error('Missing normal translation command');
console.log('Guest trial in frontend bundle', expected ? 'enabled' : 'disabled');
