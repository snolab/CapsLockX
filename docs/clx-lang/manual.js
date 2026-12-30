// Runs the examples of the manual, and the prompt. See desk.js.
"use strict";
(async () => {
  const { Desk, start } = globalThis.ClxDesk;
  const $ = (id) => document.getElementById(id);
  const make = (tag, name, text) => {
    const e = document.createElement(tag);
    if (name) e.className = name;
    if (text !== undefined) e.textContent = text;
    return e;
  };
  const still = matchMedia("(prefers-reduced-motion: reduce)");
  const narrow = matchMedia("(max-width: 58rem)");
  const desk = new Desk();
  const bench = $("bench"), stage = $("desk"), said = $("said"), field = $("line");

  // ── The window ────────────────────────────────────────────────────────────
  const inside = make("div");
  const arrow = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  arrow.innerHTML = '<path d="M1 1v16l4-4 3 7 3-1-3-7h6z" fill="#111" stroke="#fff" stroke-width="1.200"/>';
  const ring = make("i", "ring");
  stage.append(inside, ring, arrow);
  new ResizeObserver(([{ contentRect }]) => {
    stage.style.setProperty("--fit", contentRect.width / 600);
  }).observe(bench);

  function place(e, [x, y]) {
    e.style.transform = `translate(${x}px,${y}px)`;
  }

  function draw(state) {
    if (state.closed) {
      inside.replaceChildren(make("i", "gone", "The window is closed. Press “Start over”."));
      return;
    }
    const parts = [make("i", "title", "Tea list – today")];
    let pane;
    for (const item of desk.items(state)) {
      const e = make("i", item.role);
      // What scrolls is cut off at the edge of what shows it.
      const [left, top] = item.view ? [item.x - item.view[0], item.y - item.view[1]] : [item.x, item.y];
      Object.assign(e.style, { left: `${left}px`, top: `${top}px`, width: `${item.w}px`, height: `${item.h}px` });
      if (item.id === "pane") pane = e;
      (item.view ? pane : parts)[item.view ? "append" : "push"](e);
      if (["Group", "Dialog"].includes(item.role)) continue;
      const own = state[item.id];
      if (item.label) {
        e.textContent = item.secret ? "•".repeat(own.length) || item.label : own || item.label;
        if (!own) e.classList.add("hint");
        if (item.focused) e.classList.add("focus");
        if (item.focused && state.all && own) {
          e.classList.add("all");
          e.replaceChildren(make("b", "", e.textContent));
        }
      } else {
        e.textContent = item.role === "PopUpButton" ? `${item.text}: ${item.value} ▾` : item.text;
        if (item.focused) e.classList.add("focus");
        if (item.sort) e.textContent += item.sort === "ascending" ? " ▲" : " ▼";
      }
      if (["Name", "Price"].includes(item.id)) e.classList.add("head");
      if (item.enabled === false) e.classList.add("off");
      if (item.role === "CheckBox" && item.value === "1") e.classList.add("on");
    }
    inside.replaceChildren(...parts);
  }

  function say(text, name) {
    said.append(make("div", name, text || " "));
    said.scrollTop = said.scrollHeight;
  }

  // ── Playing what was recorded ─────────────────────────────────────────────
  let turn = 0;
  const nap = (ms) => new Promise((done) => setTimeout(done, ms));

  async function play(log) {
    const mine = ++turn;
    let last = log[0]?.at ?? 0;
    for (const event of log) {
      if (mine !== turn) return;
      // The made-up time, but nobody has to sit through ten seconds.
      const gap = Math.min(event.at - last, 700);
      last = event.at;
      if (gap > 12 && !still.matches) await nap(gap);
      if (mine !== turn) return;
      if (event.kind === "state") draw(event.state);
      else if (event.kind === "print") say(event.line, event.to === 2 ? "bad" : "");
      else if (event.kind === "tell") {
        stage.querySelector(".told")?.remove();
        const note = make("i", "told", event.text);
        stage.append(note);
        setTimeout(() => note.remove(), 5000);
      }
      else if (event.kind === "move") {
        const { from, to, human } = event;
        const far = Math.hypot(to[0] - from[0], to[1] - from[1]);
        if (!still.matches && far > 2) {
          const bend = human ? far * 0.12 : 0;
          const middle = [(from[0] + to[0]) / 2 + bend, (from[1] + to[1]) / 2 - bend];
          const at = ([x, y]) => ({ transform: `translate(${x}px,${y}px)` });
          await arrow.animate([at(from), at(middle), at(to)], {
            duration: human ? 250 + far : 220, easing: "ease-in-out",
          }).finished.catch(() => {});
        }
        place(arrow, to);
        ring.style.left = `${to[0] - 14}px`;
        ring.style.top = `${to[1] - 14}px`;
      } else if (event.kind === "click" && !still.matches) {
        ring.animate([{ opacity: 0.9, transform: "scale(.3)" }, { opacity: 0, transform: "scale(1.200)" }], 380);
        await nap(120);
      }
    }
  }

  /** What is still to come, such as a dialog that opens a little later. */
  async function settle() {
    for (let mine = turn; mine === turn && desk.later.length; mine++) {
      desk.pass(Math.max(0, Math.min(...desk.later.map((l) => l.at)) - desk.time));
      await play(desk.take());
    }
  }

  function over() {
    turn++;
    stage.querySelector(".told")?.remove();
    desk.take();
    desk.reset();
    desk.take();
    draw(desk.state);
    place(arrow, desk.pointer);
  }
  over();

  // ── Colours ───────────────────────────────────────────────────────────────
  const WORDS = /^(find|click|choose|turn|on|off|fill|with|type|into|read|scroll|to|drag|open|switch|app|window|capture|wait|assert|if|else|end|repeat|until|let|is|print|tell|fail|beside|in|not|timeout|exists|possible|uniq|first|last|all|k|retype|commit|m|hover|md|mu|dbl|w|mode=\w+)$/;
  function colour(pre) {
    const text = pre.textContent;
    const out = document.createDocumentFragment();
    for (const [token] of text.matchAll(/"(?:\\.|[^"\\\n])*"|'[^'\n]*'|#(?=\s)[^\n]*|\$[\w]+|[\w=]+|\s+|./g)) {
      const name = /^["'$]/.test(token) ? "s" : token.startsWith("#") && token.length > 1 ? "c" : WORDS.test(token) ? "w" : "";
      out.append(name ? make("span", name, token) : token);
    }
    pre.replaceChildren(out);
  }

  // ── Starting clx-do ───────────────────────────────────────────────────────
  const examples = [...document.querySelectorAll("pre.run, pre.repl")].map((pre) => {
    const source = pre.textContent;
    colour(pre);
    const box = make("div", "example");
    const button = make("button", "", "Run");
    button.type = "button";
    button.disabled = true;
    pre.replaceWith(box);
    box.append(pre, button);
    return { source, box, button, prompt: pre.classList.contains("repl") };
  });
  document.querySelectorAll("pre.all").forEach(colour);

  let clx;
  try {
    const answer = await fetch("clx-do.wasm");
    if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
    clx = await start(await answer.arrayBuffer(), desk);
  } catch (why) {
    say(`The interpreter did not load (${why.message}), so the examples cannot run here. Load the page again to try once more.`, "bad");
    field.disabled = true;
    return;
  }

  let open = false;
  function enter(line) {
    say(`${open ? "...>" : "clx>"} ${line}`, "in");
    const heard = clx.line(line);
    open = heard === 2;
    $("mark").textContent = open ? "...>" : "clx>";
    if (heard === 3) over();
  }

  for (const { source, box, button, prompt } of examples) {
    button.disabled = false;
    button.addEventListener("click", async () => {
      over();
      if (open) clx.line(":cancel");
      open = false;
      $("mark").textContent = "clx>";
      said.replaceChildren();
      if (narrow.matches) {
        box.after(bench);
        bench.scrollIntoView({ block: "nearest" });
      }
      if (prompt) {
        for (const line of source.split("\n")) {
          enter(line);
          await play(desk.take());
        }
        return settle();
      }
      for (const line of source.split("\n")) say(line, "in");
      const status = clx.script(source);
      const log = desk.take();
      const mine = turn + 1;
      await play(log);
      if (turn === mine) say(status === 0 ? "exit status 0" : `exit status ${status}`, status ? "bad" : "in");
      if (turn === mine) await settle();
    });
  }

  const past = [];
  let back = 0;
  $("ask").addEventListener("submit", async (event) => {
    event.preventDefault();
    const line = field.value;
    field.value = "";
    if (line.trim()) past.push(line);
    back = past.length;
    enter(line);
    const mine = turn + 1;
    await play(desk.take());
    if (turn === mine) await settle();
  });
  field.addEventListener("keydown", (event) => {
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (!step || event.isComposing) return;
    event.preventDefault();
    back = Math.max(0, Math.min(past.length, back + step));
    field.value = past[back] ?? "";
  });
  $("reset").addEventListener("click", () => {
    over();
    said.replaceChildren();
    if (open) clx.line(":cancel");
    open = false;
    $("mark").textContent = "clx>";
  });
})();

// ── The rest of the page ────────────────────────────────────────────────────
for (const tabs of document.querySelectorAll(".tabs")) {
  const pages = [...tabs.querySelectorAll("pre")];
  const bar = document.createElement("div");
  const show = (name) => {
    pages.forEach((p) => { p.hidden = p.dataset.tab !== name; });
    [...bar.children].forEach((b) => b.setAttribute("aria-pressed", b.textContent === name));
  };
  for (const { dataset } of pages) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = dataset.tab;
    button.addEventListener("click", () => show(dataset.tab));
    bar.append(button);
  }
  tabs.prepend(bar);
  show(/Win/.test(navigator.platform) ? "Windows" : "macOS");
}
{
  const links = new Map([...document.querySelectorAll("nav li a")].map((a) => [a.hash.slice(1), a]));
  const seen = new IntersectionObserver((entries) => {
    for (const { isIntersecting, target } of entries) {
      if (!isIntersecting) continue;
      links.forEach((a) => a.classList.remove("here"));
      links.get(target.id)?.classList.add("here");
    }
  }, { rootMargin: "0px 0px -75% 0px" });
  document.querySelectorAll("main h2").forEach((h) => seen.observe(h));
}
