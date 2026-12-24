import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

function frontendBundle() {
  const option = process.argv.indexOf('--frontend');
  const root = option === -1 ? fileURLToPath(new URL('../build/', import.meta.url)) : process.argv[option + 1];
  const files = readdirSync(root, { recursive: true }).filter(name => name.endsWith('.js'));
  if (!files.length) throw new Error('Missing frontend build');
  return files.map(file => readFileSync(join(root, file), 'utf8')).join('\n');
}

const expected = process.argv.includes('--enabled');
const binaryIndex = process.argv.indexOf('--binary');
const binary = binaryIndex !== -1;
const bundle = binary ? readFileSync(process.argv[binaryIndex + 1]) : frontendBundle();
const markers = ['guest_trial_translate', 'get_guest_trial_status', 'show-guest-trial', 'Aura 在线试译'];
if (binary) markers.push('AURA_GUEST_TRIAL_URL_OVERRIDE');
else markers.push('guest-trial-notice', 'guest-trial-submit', '返回在线试译', '试译最多支持');
for (const marker of markers) {
  if (bundle.includes(marker) !== expected) {
    throw new Error('Unexpected guest trial state for ' + marker);
  }
}
if (!bundle.includes('translate_text')) throw new Error('Missing normal translation command');
console.log('Guest trial in', binary ? 'native application' : 'frontend bundle', expected ? 'enabled' : 'disabled');
