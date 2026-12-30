// Runs every example of the manual with clx-do.wasm, and compares how it ends with what
// the page says (data-exit, data-out, data-err). Also: is clx-do.wasm from this source?
"use strict";
const { createHash } = require("node:crypto");
const { readFileSync, writeFileSync } = require("node:fs");
const { join } = require("node:path");
const { runInThisContext } = require("node:vm");

const here = (name) => join(__dirname, name);
// As the page does it. `require` would take it for a module, see package.json.
runInThisContext(readFileSync(here("desk.js"), "utf8"));
const { Desk, start } = globalThis.ClxDesk;
const source = () => {
  const hash = createHash("sha256");
  const names = "base64 clock code compose effect json place repl run script time view web";
  for (const name of names.split(" ").map((name) => `${name}.rs`)) {
    hash.update(readFileSync(here(`../../rs/ipc/src/${name}`), "utf8").replaceAll("\r\n", "\n"));
  }
  return `${hash.digest("hex")}\n`;
};

(async () => {
  if (process.argv[2] === "--stamp") writeFileSync(here("clx-do.source"), source());
  let bad = 0;
  const wrong = (what) => { bad++; console.error(`FAIL ${what}`); };
  if (readFileSync(here("clx-do.source"), "utf8").trim() !== source().trim()) {
    wrong("clx-do.wasm is older than rs/ipc/src; run docs/clx-lang/build.sh");
  }
  const page = readFileSync(here("index.html"), "utf8");
  const plain = (html) => html.replace(/&(gt|lt|amp|quot);/g, (_, n) => ({ gt: ">", lt: "<", amp: "&", quot: '"' })[n]);
  const wasm = readFileSync(here("clx-do.wasm"));
  let count = 0;
  for (const [, kind, more, html] of page.matchAll(/<pre class="(run|repl)"([^>]*)>([\s\S]*?)<\/pre>/g)) {
    const wanted = (key) => plain(new RegExp(`data-${key}=(["'])(.*?)\\1`).exec(more)?.[2] ?? "");
    const text = plain(html);
    const desk = new Desk();
    const clx = await start(wasm, desk);
    const status = kind === "run"
      ? clx.script(text)
      : Math.max(...text.split("\n").map((line) => clx.line(line)));
    const said = (to) => desk.log.filter((e) => e.kind === "print" && e.to === to).map((e) => e.line).join("\n");
    const as = `${text}\n  gives ${status}\n${said(1)}\n${said(2)}\n`;
    count++;
    if (process.argv.includes("-v")) console.log(`--- ${as}`);
    if (status !== Number(wanted("exit") || 0)) wrong(as);
    else if (!said(1).includes(wanted("out")) || !said(2).includes(wanted("err"))) wrong(`${as}  without what it should say`);
    else if (status === 0 && said(2)) wrong(`${as}  complains`);
  }
  if (count < 20) wrong(`only ${count} examples found`);
  if (!bad) console.log(`${count} examples run as the page says`);
  process.exitCode = bad ? 1 : 0;
})();
