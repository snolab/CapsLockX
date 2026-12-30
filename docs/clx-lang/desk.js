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
      this.down = false;
      this.state = {
        teas: TEAS.map(([name, price], id) => ({ id, name, price })),
        search: "", shown: "", note: "", code: "",
        sort: null, up: true, stars: false, focus: null, all: false,
        status: "5 teas", saving: false, dialog: false, closed: false,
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

    /** What is in the window, as clx tells it, with `on` for what a click does. */
    items(state = this.state) {
      const s = state;
      if (s.closed) return [];
      const items = [];
      const add = (id, role, text, x, y, w, h, more = {}) =>
        items.push({ id, role, text, x, y, w, h, ...more });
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
      add("status", "StaticText", s.status, 20, 368, 300, 20);
      if (s.dialog) {
        const [x, y, w, h] = [150, 120, 300, 130];
        for (const i of items) {
          const [cx, cy] = [i.x + i.w / 2, i.y + i.h / 2];
          if (cx > x && cx < x + w && cy > y && cy < y + h) i.covered = true;
        }
        add("ask", "StaticText", "Do you want to see the tips?", 170, 142, 260, 22);
        add("later", "Button", "Not now", 220, 200, 90, 30);
        add("next", "Button", "Show tips", 322, 200, 100, 30);
      }
      return items;
    }

    tree() {
      if (this.state.closed) throw "there is no app in front";
      const items = this.items().map((i) => ({
        ...i, cx: Math.floor(i.x + i.w / 2), cy: Math.floor(i.y + i.h / 2),
      }));
      return { app: "Tea list", window: "Tea list – today", states: true, items };
    }

    press() {
      const s = this.state;
      const [x, y] = this.pointer;
      this.record({ kind: "click" });
      const hit = this.items().filter(
        (i) => !i.covered && x >= i.x && x <= i.x + i.w && y >= i.y && y <= i.y + i.h,
      ).pop();
      const behind = s.dialog && !(x > 150 && x < 450 && y > 120 && y < 250);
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
      else if (hit.id === "later" || hit.id === "next") s.dialog = false;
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
      if (/^[cw]-a$/.test(name)) s.all = !!s.focus;
      else if (name === "backspace" && s.focus) {
        s[s.focus] = s.all ? "" : [...s[s.focus]].slice(0, -1).join("");
        s.all = false;
        this.searched();
      } else if (name === "enter" && s.focus === "note") this.type("\n");
      else if (name === "esc") s.dialog = false;
      else if (name === "tab") s.focus = { search: "note", note: "code", code: "search" }[s.focus] ?? "search";
      else if (/^[cw]-(end|down)$|^(end|right)$/.test(name)) s.all = false;
      else if ([...name].length === 1) this.type(name);
      this.record({ kind: "state" });
    }

    move(x, y) {
      const [fx, fy] = this.pointer;
      const human = this.mode.includes("human");
      this.pointer = [Math.max(0, Math.min(WIDTH, x)), Math.max(0, Math.min(HEIGHT, y))];
      this.record({ kind: "move", from: [fx, fy], to: [...this.pointer], human });
      if (human) this.pass(250 + Math.hypot(x - fx, y - fy));
    }

    /** One line for clx. Gives the data or nothing, or throws why not. */
    handle(line) {
      this.pass(4);
      const [verb, ...rest] = line.trim().split(/\s+/);
      const point = (words) => {
        const signed = words.every((w) => /^[+-]\d+$/.test(w));
        if (words.length !== 2 || !(signed || words.every((w) => /^\d+$/.test(w)))) {
          throw "a point is `400 300`, or `+10 -5` from where the pointer is";
        }
        const [a, b] = words.map(Number);
        return signed ? [this.pointer[0] + a, this.pointer[1] + b] : [a, b];
      };
      switch (verb) {
        case "?":
          if (rest[0] === "ping") return "capslockx (the window in this page)";
          if (rest[0] === "pos") return this.pointer.join(" ");
          if (rest[0] === "mode") return this.mode;
          if (rest[0] === "caps") {
            return JSON.stringify({ clx: "the window in this page", system: "page", language: "draft", act: "ok", points: "ok", read: "ok", ocr: "ok", capture: "not_supported: this page has no files", whole_screen: "ok" });
          }
          if (rest[0] === "capture") throw "not_supported: this page has no files, so try it with clx-do on your computer";
          if (rest[0] === "tree") {
            this.pass(30);
            return JSON.stringify(this.tree());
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
        case "md": this.down = true; return;
        case "mu": this.down = false; return;
        case "drag": {
          const [from, to] = rest.join(" ").split("->").map((p) => p.trim().split(/\s+/));
          if (!to) throw "write `drag 10 20 -> 300 20`";
          const at = (w) => (w[0] === "cur" ? (w.length > 1 ? point(w.slice(1)) : this.pointer) : point(w));
          this.move(...at(from));
          return void this.move(...at(to.slice(0, to[0] === "cur" ? 3 : 2)));
        }
        case "scroll": return;
        case "w": {
          const t = /^(\d+(?:\.\d+)?)(ms|s)$/.exec(rest[0] ?? "");
          if (!t) throw "write `w 100ms` or `w 2s`";
          return void this.pass(Number(t[1]) * (t[2] === "s" ? 1000 : 1));
        }
        case "k": {
          const text = line.trim().slice(1).trim();
          if (text.startsWith('"')) return void this.type(JSON.parse(text));
          const known = /^([csaw]-)*(enter|return|tab|space|esc|escape|backspace|bs|delete|del|left|right|up|down|home|end|pageup|pgup|pagedown|pgdn|f\d\d?|.)$/;
          if (!known.test(text)) throw `there is no key \`${text}\``;
          return void this.key({ return: "enter", bs: "backspace", escape: "esc", space: " " }[text] ?? text);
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
          if (typeof why !== "string") throw why;
          said = `err ${why}`;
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

  root.ClxDesk = { Desk, start };
})(globalThis);
