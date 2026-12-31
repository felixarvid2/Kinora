// Run twice from a tauri-driver using an isolated empty KINORA_DATA_DIR.
// A real process restart between runs tests the native boundary at startup.
import assert from "node:assert/strict";
import { existsSync, readdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { setTimeout as wait } from "node:timers/promises";

const [phase, output] = process.argv.slice(2);
const data = resolve(output, "data");
assert.ok(phase === "create" || phase === "open");
assert.equal(process.env.KINORA_DATA_DIR, data);
if (phase === "create") assert.ok(!existsSync(data) || !readdirSync(data).length);
else assert.ok(existsSync(resolve(data, "profiles/main.pin")));
async function request(method,path,body) {
  const result = await fetch("http://127.0.0.1:4444" + path, {
    method, headers:{"content-type":"application/json"}, body:body && JSON.stringify(body)
  });
  const {value} = await result.json();
  if (value?.error) throw new Error(value.message);
  return value;
}
const app = process.env.KINORA_APP || new URL("../target/debug/kinora",import.meta.url).pathname;
const caps = {capabilities:{alwaysMatch:{"tauri:options":{application:app}}}};
const {sessionId} = await request("POST","/session",caps);
const base="/session/"+sessionId;
const run = (script,args=[])=>request("POST",base+"/execute/async",{script,args});
const invoke = (name, args={})=>run(
  "window.__TAURI_INTERNALS__.invoke(arguments[0],arguments[1]).then(v=>arguments[2]({ok:v}),e=>arguments[2]({denied:e}))",[name,args]
);
async function until(test) {
  for(let n=0;n<150;n++) {
    if(await run("arguments[0](!!("+test+"))")) return;
    await wait(150);
  }
  throw new Error("Timed out waiting for "+test);
}

try {
  await until("window.__TAURI_INTERNALS__ && document.querySelector('main')");
  if (phase==="create") {
    assert.equal((await invoke("app_info")).ok?.dataDir,data);
    assert.deepEqual((await invoke("local_profiles")).ok,[{id:"",name:"",hasPin:false}]);
    assert.ok(!(await invoke("change_profile_pin",{current:"",newPin:"0081"})).denied);
    assert.equal((await invoke("local_profiles")).ok[0].hasPin,true);
    console.log("Set main profile PIN in isolated app");
  } else {
    await until("document.querySelector('main input[type=password]')");
    assert.equal((await invoke("local_profiles")).ok[0].hasPin,true);
    for(const cmd of ["get_settings","list_libraries","app_info","stream_activity","change_profile_pin"]) {
      assert.equal((await invoke(cmd)).denied,"pin_locked",cmd);
    }
    const screenshot=await request("GET",base+"/screenshot");
    writeFileSync(resolve(output,"locked.png"),Buffer.from(screenshot,"base64"));
    const type = pin=>run([
      "const field=document.querySelector('input[type=password]');",
      "Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(field,arguments[0]);",
      "field.dispatchEvent(new Event('input',{bubbles:true}));",
      "setTimeout(()=>{ document.querySelector('form button[type=submit]').click(); arguments[1](); },70);"
    ].join(""),[pin]);
    await type("1100");
    await until("document.querySelector('[role=alert]')");
    assert.equal((await invoke("list_libraries")).denied,"pin_locked");
    await type("0081");
    await until("document.querySelector('main') && !document.querySelector('main input[type=password]') && !window.__KINORA_LOCKED__");
    assert.equal((await invoke("app_info")).ok?.dataDir,data);
    assert.ok((await invoke("get_settings")).ok?.interface);
    assert.ok(!(await invoke("change_profile_pin",{current:"0081",newPin:null})).denied);
    console.log("Restart, locked commands, incorrect PIN, unlock UI and PIN removal OK");
  }
} finally {
  await request("DELETE",base);
}
