// The window that the manual works on, and the host of clx-do.wasm.
//
// clx-do.wasm is the interpreter of clx-do itself (rs/ipc/src). This file takes the
// place of clx: it answers `? tree`, `m`, `click`, `k` and so on, for one made-up window.
// Time is made up too, so a `wait` of ten seconds costs nothing and always ends the same.
// What happens is recorded, and the page plays it afterwards.
"use strict";
(function (root) {
  const WIDTH = 600, HEIGHT = 400;
  const TEAS = [
    ["Sencha", 4.5], ["Assam", 3.2], ["Oolong", 6.8], ["Earl Grey", 3.9], ["Rooibos", 2.7],
  ];
  const SIZES = ["Small", "Medium", "Large"];
  const TIPS = [
    "Warm the pot first.", "One spoon for each cup, and one for the pot.",
    "Black tea likes boiling water.", "Green tea does not: 75 °C are enough.",
    "Three minutes, not more.", "Milk goes in last.", "Keep it dry, dark and cold.",
  ];
  // Where the tips are, over the list, and how far one can scroll in them.
  const PANE = [20, 114, 560, 150], MOST = TIPS.length * 30 + 48 - PANE[3];
  const APP = "Tea list", WINDOW = "Tea list – today";
  const UNITS = { y: 365.25 * 864e5, d: 864e5, h: 36e5, m: 6e4, s: 1e3, ms: 1 };
  const within = ([x, y, w, h], [px, py]) => px >= x && px <= x + w && py >= y && py <= y + h;
  const middle = (i) => [i.x + i.w / 2, i.y + i.h / 2];

  class Desk {
    constructor() {
      this.log = [];
      this.reset();
    }

    reset() {
      this.time = 0;
      this.later = [];
      this.pointer = [300, 385];
      this.mode = "normal";
      this.shared = "normal";
      this.typed = "";
      this.state = {
        teas: TEAS.map(([name, price], id) => ({ id, name, price })),
        search: "", shown: "", note: "", code: "",
        sort: null, up: true, stars: false, focus: null, all: false,
        size: "Medium", list: false, status: "5 teas", saving: false,
        dialog: false, tips: false, scroll: 0, closed: false,
      };
      this.record({ kind: "state" });
    }

    record(event) {
      if (event.kind === "state") event.state = structuredClone(this.state);
      this.log.push({ at: this.time, ...event });
    }

    /** The recording since the last call. */
    take() {
      const log = this.log;
      this.log = [];
      return log;
    }

    pass(ms) {
      const end = this.time + ms;
      for (;;) {
        this.later.sort((a, b) => a.at - b.at);
        if (!this.later.length || this.later[0].at > end) break;
        const { at, act } = this.later.shift();
        this.time = Math.max(this.time, at);
        act(this.state);
        this.record({ kind: "state" });
      }
      this.time = end;
    }

    soon(ms, act) {
      this.later.push({ at: this.time + ms, act });
    }

    rows() {
      const s = this.state;
      const rows = s.teas.filter((t) => t.name.toLowerCase().includes(s.shown.toLowerCase()));
      if (s.sort) {
        const by = (a, b) => (s.sort === "Price" ? a.price - b.price : a.name.localeCompare(b.name));
        rows.sort((a, b) => (s.up ? by(a, b) : by(b, a)));
      }
      return rows;
    }

    /** What is in the window, as clx tells it, also what is out of view. */
    items(state = this.state) {
      const s = state;
      if (s.closed) return [];
      const items = [];
      const add = (id, role, text, x, y, w, h, more = {}) =>
        items.push({ id, role, text, x, y, w, h, ...more });
      const cover = (place, by) => {
        for (const i of items) if (within(place, middle(i))) Object.assign(i, { covered: true, own: true, by });
      };
      add("close", "WindowButton", "Close", 12, 8, 14, 14);
      const field = (id, role, label, x, y, w, h, more = {}) =>
        add(id, role, s[id] || label, x, y, w, h, {
          label, ...(s[id] && !more.secret ? { value: s[id] } : {}),
          ...(s.focus === id ? { focused: true } : {}), ...more,
        });
      field("search", "TextField", "Search", 20, 44, 250, 28);
      add("stars", "CheckBox", "Show stars", 290, 48, 110, 20, { value: s.stars ? "1" : "0" });
      add("tips", "Button", "Tips", 430, 44, 64, 28);
      add("save", "Button", "Save", 506, 44, 74, 28, s.saving ? { enabled: false } : {});
      const sorted = (name) =>
        s.sort === name ? { sort: s.up ? "ascending" : "descending" } : {};
      add("Name", "Button", "Name", 20, 86, 260, 24, sorted("Name"));
      add("Price", "Button", "Price", 290, 86, 110, 24, sorted("Price"));
      Desk.prototype.rows.call({ state: s }).forEach((tea, n) => {
        const y = 114 + n * 30;
        add(`name${tea.id}`, "StaticText", tea.name, 28, y + 5, 180, 20);
        if (s.stars) add(`star${tea.id}`, "StaticText", "★★★★☆", 210, y + 5, 70, 20);
        add(`price${tea.id}`, "StaticText", `$ ${tea.price.toFixed(2)}`, 298, y + 5, 90, 20);
        add(`remove${tea.id}`, "Button", "Remove", 500, y + 2, 80, 26);
      });
      field("note", "TextArea", "Note", 20, 276, 370, 80);
      field("code", "TextField", "Door code", 410, 276, 170, 28, { secret: true });
      add("size", "PopUpButton", "Cup size", 410, 320, 170, 28, { value: s.size });
      add("status", "StaticText", s.status, 20, 368, 300, 20);
      if (s.tips) {
        const [x, y, w, h] = PANE;
        cover(PANE, "the tips");
        add("pane", "Group", "Tips", x, y, w, h);
        const part = (id, role, text, top, w, h) => {
          const place = [x + 16, y + 10 + top - s.scroll, w, h];
          const out = !within(PANE, [place[0], place[1] + h / 2]);
          add(id, role, text, ...place, { depth: 1, view: PANE, ...(out ? { out } : {}) });
        };
        TIPS.forEach((tip, n) => part(`tip${n}`, "StaticText", tip, n * 30, 420, 20));
        part("got", "Button", "Got it", TIPS.length * 30, 90, 28);
      }
      if (s.dialog) {
        const place = [150, 120, 300, 130];
        cover(place, "the question");
        add("dialog", "Dialog", "Tips", ...place);
        const inside = { depth: 1 };
        add("ask", "StaticText", "Do you want to see the tips?", 170, 142, 260, 22, inside);
        add("later", "Button", "Not now", 220, 200, 90, 30, inside);
        add("next", "Button", "Show tips", 322, 200, 100, 30, inside);
      }
      if (s.list) {
        // As on a Mac: a click beside it only closes it.
        cover([0, 0, WIDTH, HEIGHT], "an open menu");
        SIZES.forEach((name, n) => {
          const place = [410, 268 + n * 28, 170, 28];
          add(`size${n}`, "MenuItem", name, ...place, within(place, this.pointer) ? { focused: true } : {});
        });
      }
      return items;
    }

    tree(beyond) {
      if (this.state.closed) throw "no_window: no window is in front";
      const items = this.items().filter((i) => beyond || !i.out).map((i) => {
        const [cx, cy] = middle(i).map(Math.floor);
        return { ...i, cx, cy };
      });
      return { app: APP, window: WINDOW, states: true, items };
    }

    press() {
      const s = this.state;
      this.record({ kind: "click" });
      const hit = this.items().filter(
        (i) => !i.covered && !i.out && within([i.x, i.y, i.w, i.h], this.pointer),
      ).pop();
      if (s.list) {
        if (hit) s.size = hit.text;
        s.list = false;
        return this.record({ kind: "state" });
      }
      const behind = s.dialog && !within([150, 120, 300, 130], this.pointer);
      s.focus = null;
      s.all = false;
      const count = () => {
        const n = this.rows().length;
        s.status = s.shown ? `${n} ${n === 1 ? "result" : "results"}` : `${n} teas`;
      };
      if (!hit || (behind && !["search", "note", "code"].includes(hit.id) && hit.id !== "close")) {
        // Nothing there.
      } else if (["search", "note", "code"].includes(hit.id)) s.focus = hit.id;
      else if (hit.id === "close") s.closed = true;
      else if (hit.id === "stars") s.stars = !s.stars;
      else if (hit.id === "tips") this.soon(400, (s) => { s.dialog = true; });
      else if (hit.id === "size") s.list = true;
      else if (hit.id === "got") s.tips = false;
      else if (hit.id === "later" || hit.id === "next") {
        s.dialog = false;
        if (hit.id === "next") [s.tips, s.scroll] = [true, 0];
      }
      else if (hit.id === "Name" || hit.id === "Price") {
        s.up = s.sort === hit.id ? !s.up : false;
        s.sort = hit.id;
      } else if (hit.id === "save" && !s.saving) {
        s.saving = true;
        s.status = "Saving …";
        this.soon(1200, (s) => {
          s.saving = false;
          s.status = `Saved ${s.teas.length} teas`;
        });
      } else if (hit.id.startsWith("remove")) {
        s.teas = s.teas.filter((t) => `remove${t.id}` !== hit.id);
        count();
      }
      this.record({ kind: "state" });
    }

    /** What was pressed on a tea, and let go on another one, takes its place. */
    drop(from) {
      const s = this.state;
      const row = ([x, y]) => (x > 20 && x < 490 && !s.tips ? this.rows()[Math.floor((y - 114) / 30)] : undefined);
      const [tea, place] = [row(from), row(this.pointer)];
      if (!tea || !place || s.sort || s.dialog) return;
      const at = s.teas.indexOf(place);
      s.teas = s.teas.filter((t) => t !== tea);
      s.teas.splice(at, 0, tea);
      this.record({ kind: "state" });
    }

    scroll(far) {
      const s = this.state;
      s.scroll = Math.max(0, Math.min(MOST, s.scroll + far));
      this.record({ kind: "state" });
    }

    type(text) {
      const s = this.state;
      if (!s.focus) return;
      const step = this.mode.includes("human") ? 90 : 4;
      for (const c of text) {
        s[s.focus] = (s.all ? "" : s[s.focus]) + c;
        s.all = false;
        this.pass(step);
        this.record({ kind: "state" });
      }
      this.searched();
    }

    searched() {
      if (this.state.focus !== "search") return;
      this.soon(500, (s) => {
        s.shown = s.search;
        const n = Desk.prototype.rows.call({ state: s }).length;
        s.status = s.shown ? `${n} ${n === 1 ? "result" : "results"}` : `${n} teas`;
      });
    }

    key(name) {
      const s = this.state;
      if (name === "c-a") s.all = !!s.focus;
      else if (name === "backspace" && s.focus) {
        s[s.focus] = s.all ? "" : [...s[s.focus]].slice(0, -1).join("");
        s.all = false;
        this.searched();
      } else if (name === "enter" && s.focus === "note") this.type("\n");
      else if (name === "esc") s[s.list ? "list" : s.dialog ? "dialog" : "tips"] = false;
      else if (name === "tab") s.focus = { search: "note", note: "code", code: "search" }[s.focus] ?? "search";
      else if (/^[cw]-(end|down)$|^(end|right)$/.test(name)) s.all = false;
      else if (/^(s-)?.$/u.test(name)) this.type(name.startsWith("s-") ? name.slice(2).toUpperCase() : name);
      this.record({ kind: "state" });
    }

    move(x, y) {
      const [fx, fy] = this.pointer;
      const human = this.mode.includes("human");
      this.pointer = [Math.max(0, Math.min(WIDTH, x)), Math.max(0, Math.min(HEIGHT, y))];
      this.record({ kind: "move", from: [fx, fy], to: [...this.pointer], human });
      if (human) this.pass(250 + Math.hypot(x - fx, y - fy));
    }

    /** One line for clx. Gives the data or nothing, or throws why not. Whether it is written
        correctly, the interpreter has looked before. */
    handle(line) {
      this.pass(4);
      const [verb, ...rest] = line.trim().split(/\s+/);
      const point = (words) => {
        const [a, b] = words.slice(-2).map(Number);
        const far = words[0] !== "to" && words.some((w) => /^[+-]/.test(w));
        return far ? [this.pointer[0] + a, this.pointer[1] + b] : [a, b];
      };
      const text = () => {
        const [, quoted = ""] = /"((?:\\.|[^"\\])*)"/.exec(line) ?? [];
        return quoted.replace(/\\(.)/g, (_, c) => ({ n: "\n", t: "\t" })[c] ?? c);
      };
      const s = this.state;
      switch (verb) {
        case "?":
          if (rest[0] === "ping") return "capslockx (the window in this page)";
          if (rest[0] === "pos") return this.pointer.join(" ");
          if (rest[0] === "mode") return this.mode;
          if (rest[0] === "ready") return;
          if (rest[0] === "caps") {
            return JSON.stringify({ clx: "the window in this page", system: "page", language: "1", act: "ok", points: "ok", read: "ok", ocr: "ok", capture: "not_supported: this page has no files", whole_screen: "ok" });
          }
          if (rest[0] === "capture") throw "not_supported: this page has no files, so try it with clx-do on your computer";
          if (rest[0] === "tree") {
            this.pass(30);
            return JSON.stringify(this.tree(rest[1] === "all"));
          }
          if (rest[0] === "ocr") {
            this.pass(200);
            const seen = this.tree().items.filter((i) => i.text && !i.secret && !i.covered && i.role !== "WindowButton");
            const items = seen.map(({ text, x, y, w, h, cx, cy }) => ({ text, x, y, w, h, cx, cy }));
            return JSON.stringify({ items });
          }
          throw `no such query: ${line}`;
        case "m": case "hover":
          return void this.move(...point(rest));
        case "click": case "dbl": {
          if (rest.some((w) => /^(r|right|m|middle)$/.test(w))) return void this.record({ kind: "click" });
          const times = verb === "dbl" || rest.includes("x2") ? 2 : 1;
          for (let n = 0; n < times; n++) this.press();
          return;
        }
        case "md": this.from = this.pointer; return;
        case "mu": return void (this.from && this.drop(this.from), this.from = null);
        case "drag": {
          const [from, to] = rest.join(" ").split("->").map((p) => p.match(/cur|to|[+-]?\d+/g));
          const at = (words) => (words.length > 1 ? point(words) : this.pointer);
          this.move(...at(from));
          const pressed = this.pointer;
          this.move(...at(to));
          return void this.drop(pressed);
        }
        case "scroll": {
          const [way, far = "3"] = rest;
          const down = { down: 1, up: -1 }[way] ?? 0;
          const pixels = parseInt(far, 10) * (far.endsWith("px") ? 1 : 16);
          if (s.tips && within(PANE, this.pointer)) this.scroll(down * pixels);
          return;
        }
        case "reveal": {
          const it = this.items().find((i) => i.id === rest[0]);
          if (!it) throw "not_found: it is not there any more";
          const [, top, , high] = PANE;
          if (it.view) this.scroll(Math.min(it.y - top - 6, 0) + Math.max(it.y + it.h - top - high + 6, 0));
          return;
        }
        case "open": {
          const name = text();
          if (name.toLowerCase() !== APP.toLowerCase()) throw `not_found: no program is called "${name}"; in this page there is only "${APP}"`;
          if (!s.closed) return;
          this.pass(400);
          s.closed = false;
          return void this.record({ kind: "state" });
        }
        case "switch": {
          const plain = (part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
          const wanted = new RegExp(`^${text().split("*").map(plain).join(".*")}$`);
          const own = rest[1] === "app" ? APP : WINDOW;
          if (s.closed || !wanted.test(own)) throw `not_found: no ${rest[1]} is called "${text()}"; in this page there is only "${own}"`;
          return;
        }
        case "tell": return void this.record({ kind: "tell", text: text() });
        case "retype": {
          const own = s[s.focus];
          if (s.focus && own.endsWith(this.typed)) s[s.focus] = own.slice(0, own.length - this.typed.length);
          this.typed = text();
          return void this.type(this.typed);
        }
        case "commit": this.typed = ""; return;
        case "w": {
          const parts = [...rest[0].matchAll(/([\d.]+)(ms|[ydhms])/g)];
          return void this.pass(parts.reduce((sum, [, n, unit]) => sum + n * UNITS[unit], 0));
        }
        case "k": {
          const what = line.trim().slice(1).trim();
          if (what.startsWith('"')) return void this.type((this.typed = text()));
          const [key, times = "x1"] = what.split(/\s+/);
          for (let n = Number(times.slice(1)); n > 0; n--) this.key({ return: "enter", bs: "backspace", escape: "esc", space: " " }[key] ?? key);
          return;
        }
        case "cfg":
          if (!rest.length) return `mode=${this.shared}`;
          this.mode = this.shared = rest.join(" ").replace(/^(mode|speed)=/, "");
          return;
        case "": return;
      }
      if (/^(mode|kbd|mousemode)=/.test(verb)) {
        const mode = /mode=(human|normal|god)/.exec(line.replace(/mousemode=\S+/, ""));
        if (mode) this.mode = mode[1] === "human" ? "human kbd=laptop mousemode=trackpad" : mode[1];
        return;
      }
      throw `the window in this page cannot do \`${verb}\`; the real clx may`;
    }
  }

  /** Starts clx-do on `desk`. `bytes` is clx-do.wasm. */
  async function start(bytes, desk) {
    const decoder = new TextDecoder(), encoder = new TextEncoder();
    let wasm, answer, partial = { 1: "", 2: "" };
    const memory = () => new Uint8Array(wasm.memory.buffer);
    const text = (at, len) => decoder.decode(memory().slice(at, at + len));
    const page = {
      now: () => desk.time,
      pause: (ms) => desk.pass(ms),
      // Rust writes a line in pieces.
      print(to, at, len) {
        const lines = (partial[to] + text(at, len)).split("\n");
        partial[to] = lines.pop();
        for (const line of lines) desk.record({ kind: "print", to, line });
      },
      ask(at, len) {
        let said;
        try {
          const data = desk.handle(text(at, len));
          said = data === undefined ? "ok" : `ok ${data}`;
        } catch (why) {
          // Thrown on through the interpreter, a mistake in this file would end it.
          said = `err ${typeof why === "string" ? why : `failed: ${why}`}`;
        }
        answer = encoder.encode(said.replace(/[\r\n]/g, " "));
        return answer.length;
      },
      take: (to) => memory().set(answer, to),
      connected: () => { desk.mode = desk.shared; },
    };
    wasm = (await WebAssembly.instantiate(bytes, { page })).instance.exports;
    const give = (what) => (source) => {
      const bytes = encoder.encode(source);
      const at = wasm.room(bytes.length);
      memory().set(bytes, at);
      return wasm[what](at, bytes.length);
    };
    return { line: give("line"), script: give("script") };
  }

  root.ClxDesk = { Desk, start, PANE };
})(globalThis);
