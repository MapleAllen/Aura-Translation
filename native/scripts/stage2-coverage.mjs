// Match original Rust cases by module and test name, keeping ignored cases
// separate. A higher total alone would hide a missing regression.
import {readFileSync, writeFileSync} from 'node:fs'
import assert from 'node:assert/strict'
import {join} from 'node:path'
const [baseline,dir,log]=process.argv.slice(2)
function casesIn(path) {
  let crate=''
  const cases=[]
  for(const line of readFileSync(path,'utf8').split(/\r?\n/)){
    const unit=/Running unittests .*\((?:.*[\\/])?(aura_\w+)-[0-9a-f]+/.exec(line)
    if(unit)crate=unit[1]
    const test=/^test (\S+) \.\.\. (ok|ignored)\b/.exec(line)
    if(test)cases.push({crate,name:test[1],status:test[2]})
  }
  return cases
}
const old=casesIn(baseline),now=casesIn(join(dir,log))
function migrated(name){
  return name.replace('selection::platform::','selection::win32::')
    .replace('diagnostics::tests::panic_hook_records_only_the_time_and_event_code','diagnostics::log::tests::scoped_panic_log_contains_only_time_and_code')
    .replace('diagnostics::tests::rotation_and_recovery_never_replay_file_contents','diagnostics::log::tests::rotation_and_recovery_never_replay_file_contents')
    .replace('desktop::tests::discovery_bounds_models','desktop::discovery_tests::discovery_bounds_models')
    .replace(/^translate::tests::(cancelling_an_active_request|cancelling_before_start|duplicate_registration_leaves)/,'request::tests::$1')
}
const matches=old.map(o=>({before:o,after:now.find(t=>t.name===migrated(o.name)&&t.status===o.status)}))
const totals=rows=>({passed:rows.filter(t=>t.status==='ok').length,ignored:rows.filter(t=>t.status==='ignored').length})
const missing=matches.filter(m=>!m.after).map(m=>m.before.name)
const counts={before:totals(old),after:totals(now),missing,retainedByCrate:{}}
for(const {after} of matches) if(after?.status==='ok') counts.retainedByCrate[after.crate]=(counts.retainedByCrate[after.crate]??0)+1
writeFileSync(join(dir,'coverage.json'),JSON.stringify({counts,matches},null,2)+'\n')
console.log(JSON.stringify(counts))
assert.deepEqual(counts.before,{passed:289,ignored:3})
assert.deepEqual(missing,[])
