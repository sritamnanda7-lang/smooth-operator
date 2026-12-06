// SPDX-License-Identifier: FSL-1.1-MIT
// Read-only lint for rig checks (plan R4). Pure: source text in, violations out. Text-based on purpose (no parser
// dependency): it is strict and may flag harmless code; the fix is to rewrite the check, not to relax the lint.
// Only `checks/cleanup.mjs` may mutate, and no other check may import it.

export const CLEANUP_FILE = "cleanup.mjs";

// Page/browser methods that act on the page or the browser. Any call (or computed access) is a violation.
export const FORBIDDEN_CALLS = [
  "click", "dblclick", "fill", "type", "press", "check", "uncheck", "setChecked", "selectOption", "setInputFiles",
  "dispatchEvent", "hover", "tap", "focus", "blur", "dragTo", "dragAndDrop", "goto", "reload", "goBack", "goForward",
  "close", "setContent", "route", "unroute", "routeFromHAR", "addInitScript", "addScriptTag", "addStyleTag",
  "exposeFunction", "exposeBinding", "newPage", "newContext", "newCDPSession", "newBrowserCDPSession", "grantPermissions",
  "addCookies", "clearCookies", "setExtraHTTPHeaders", "setOffline", "setViewportSize", "bringToFront", "setGeolocation",
  "evaluateHandle", "waitForEvent", "pause", "setDefaultNavigationTimeout",
];
// Properties that are input devices: even touching them is a violation.
export const FORBIDDEN_PROPS = ["keyboard", "mouse", "touchscreen"];
// Inside a page function (evaluate / $eval): calls and names that change the page or leave it.
const PAGE_BAD_CALLS = [
  "click", "submit", "focus", "blur", "remove", "play", "pause", "dispatchEvent", "scroll", "scrollTo", "scrollIntoView",
  "append", "appendChild", "prepend", "insertBefore", "insertAdjacentHTML", "replaceWith", "write", "setAttribute",
  "removeAttribute", "open", "execCommand", "requestFullscreen", "load", "fetch", "sendBeacon", "postMessage", "eval",
];
const PAGE_BAD_NAMES = ["XMLHttpRequest", "WebSocket", "localStorage", "sessionStorage", "document.cookie", "indexedDB", "Function("];
// Reads that are allowed but return the value of a property are fine; these ones start things.
const BAD_IMPORTS = ["child_process", "node:child_process", "node:net", "node:http", "node:https", "node:dgram", "node:vm"];

/** Removes // and /* *\/ comments but keeps line numbers (newlines survive). Strings are kept on purpose. */
export function stripComments(src) {
  let out = "";
  let i = 0;
  let q = null;
  while (i < src.length) {
    const c = src[i];
    const n = src[i + 1];
    if (q) {
      out += c;
      if (c === "\\") { out += n ?? ""; i += 2; continue; }
      if (c === q) q = null;
      i++;
    } else if (c === '"' || c === "'" || c === "`") { q = c; out += c; i++; }
    else if (c === "/" && n === "/") { while (i < src.length && src[i] !== "\n") i++; }
    else if (c === "/" && n === "*") {
      i += 2;
      while (i < src.length && !(src[i] === "*" && src[i + 1] === "/")) { if (src[i] === "\n") out += "\n"; i++; }
      i += 2;
    } else { out += c; i++; }
  }
  return out;
}

const lineOf = (text, idx) => text.slice(0, idx).split("\n").length;

/** Text of the balanced (...) that starts at `open` (index of "("), or null if unbalanced. */
export function balanced(text, open) {
  let depth = 0;
  let q = null;
  for (let i = open; i < text.length; i++) {
    const c = text[i];
    if (q) { if (c === "\\") i++; else if (c === q) q = null; continue; }
    if (c === '"' || c === "'" || c === "`") q = c;
    else if (c === "(") depth++;
    else if (c === ")" && --depth === 0) return text.slice(open + 1, i);
  }
  return null;
}

/** Body text (between the braces) of \`const NAME = (...) => { ... }\` or \`function NAME(...) { ... }\`, or null. */
export function functionBody(code, name) {
  const re = new RegExp("(?:const\\s+" + name + "\\s*=\\s*(?:async\\s*)?(?:\\([^)]*\\)|[\\w$]+)\\s*=>|function\\s+" + name + "\\s*\\([^)]*\\))\\s*\\{");
  const m = re.exec(code);
  if (!m) return null;
  let depth = 0;
  const open = m.index + m[0].length - 1;
  for (let i = open; i < code.length; i++) {
    if (code[i] === "{") depth++;
    else if (code[i] === "}" && --depth === 0) return code.slice(open + 1, i);
  }
  return null;
}

const MEMBER_ASSIGN = /[\w$\])]\s*\.\s*[\w$]+\s*(?:[-+*/%|&^]|\*\*|<<|>>>?|\|\||&&|\?\?)?=(?![=>])/;
const INDEX_ASSIGN = /\]\s*(?:[-+*/%|&^]|\|\||&&|\?\?)?=(?![=>])/;
const INCDEC = /\.\s*[\w$]+\s*(?:\+\+|--)|(?:\+\+|--)\s*[\w$]+\s*\.|\]\s*(?:\+\+|--)/;

/** Violations inside one page function body (the text handed to evaluate). */
export function pageFunctionProblems(body) {
  const bad = [];
  if (MEMBER_ASSIGN.test(body) || INDEX_ASSIGN.test(body)) bad.push("assigns to a property or index");
  if (/\bdelete\s/.test(body)) bad.push("uses delete");
  for (const m of PAGE_BAD_CALLS) if (new RegExp("\\.\\s*" + m + "\\s*\\(|\\b" + m + "\\s*\\(").test(body)) bad.push("calls " + m + "()");
  for (const n of PAGE_BAD_NAMES) if (body.includes(n)) bad.push("uses " + n);
  if (/\blocation\s*=[^=]/.test(body) || /\blocation\.(?:assign|replace|reload)\s*\(/.test(body)) bad.push("changes location");
  if (INCDEC.test(body)) bad.push("increments a property");
  return bad;
}

/**
 * @param {string} src file text
 * @param {{file?: string}} opts file name decides the cleanup exemption (basename only)
 * @returns {{line: number, rule: string, detail: string}[]}
 */
export function lintSource(src, { file = "check.mjs" } = {}) {
  const base = file.split("/").pop();
  if (base === CLEANUP_FILE) return [];
  const code = stripComments(src);
  const v = [];
  const add = (idx, rule, detail) => v.push({ line: lineOf(code, idx), rule, detail });

  for (const name of FORBIDDEN_CALLS) {
    const re = new RegExp("\\.\\s*" + name + "\\s*\\(|\\?\\.\\s*" + name + "\\s*\\(", "g");
    for (const m of code.matchAll(re)) add(m.index, "forbidden-call", "." + name + "() is not read-only");
    const br = new RegExp("\\[\\s*[\"'`]" + name + "[\"'`]\\s*\\]", "g");
    for (const m of code.matchAll(br)) add(m.index, "forbidden-call", '["' + name + '"] is not read-only');
  }
  // Not only calls: reading a forbidden method as a value (const f = page.click), destructuring it
  // (const { click } = page), or passing it around (.bind/.call/.apply, Reflect) lets it be called out of sight.
  const alt = [...FORBIDDEN_CALLS, ...FORBIDDEN_PROPS].join("|");
  for (const m of code.matchAll(new RegExp("\\.\\s*(?:" + FORBIDDEN_CALLS.join("|") + ")\\b(?!\\s*\\()", "g"))) {
    add(m.index, "forbidden-access", m[0].trim() + " read as a value (not a call) is not read-only");
  }
  for (const m of code.matchAll(new RegExp("\\{[^{}]*\\b(?:" + alt + ")\\b[^{}]*\\}\\s*(?:=(?![=>])|\\)\\s*=>)", "g"))) {
    add(m.index, "destructure", "destructuring a forbidden name (" + m[0].slice(0, 30).replace(/\s+/g, " ") + ")");
  }
  for (const m of code.matchAll(/\bReflect\b/g)) add(m.index, "reflect", "Reflect can call a forbidden method indirectly");
  for (const m of code.matchAll(/\.\s*(?:bind|call|apply)\s*\(/g)) add(m.index, "indirect-call", m[0].trim() + " can call a forbidden method indirectly");
  for (const prop of FORBIDDEN_PROPS) {
    for (const m of code.matchAll(new RegExp("\\.\\s*" + prop + "\\b", "g"))) add(m.index, "input-device", "." + prop + " is an input device");
  }
  // x[expr](...) hides which method is called.
  for (const m of code.matchAll(/[\w$)\]]\s*\[[^\]\n]+\]\s*\(/g)) add(m.index, "computed-call", "computed method call hides the method name");

  // evaluate / $eval / $$eval / waitForFunction: only a function literal, and a read-only body.
  for (const m of code.matchAll(/\.\s*(evaluate|\$eval|\$\$eval|waitForFunction)\s*\(/g)) {
    const open = m.index + m[0].length - 1;
    const arg = balanced(code, open);
    if (arg === null) { add(m.index, "evaluate", "unbalanced call"); continue; }
    let t = arg.trim();
    if (/^[\w$]+$/.test(t)) {
      // A named function defined in this file: lint its body instead.
      const def = functionBody(code, t);
      if (def === null) { add(m.index, "evaluate", m[1] + "(" + t + "): cannot find a \"const " + t + " = (...) => { ... }\" in this file to lint"); continue; }
      for (const why of pageFunctionProblems(def)) add(m.index, "evaluate-side-effect", t + " body " + why);
      continue;
    }
    if (!/^(?:async\s*)?(?:\([^)]*\)|[\w$]+)\s*=>|^(?:async\s+)?function\b/.test(t) && !/^(?:[\w$]+\s*,\s*)?(?:async\s*)?(?:\([^)]*\)|[\w$]+)\s*=>/.test(t)) {
      // allow $eval("sel", fn): selector string first, then the function literal
      if (!/^["'`][^"'`]*["'`]\s*,\s*(?:async\s*)?(?:\([^)]*\)|[\w$]+)\s*=>/.test(t)) {
        add(m.index, "evaluate", m[1] + " must be given a function literal (a string is code we cannot lint)");
        continue;
      }
    }
    for (const why of pageFunctionProblems(t)) add(m.index, "evaluate-side-effect", m[1] + " body " + why);
  }

  for (const m of code.matchAll(/(?<![\w$.])eval\s*\(|\bnew\s+Function\b/g)) add(m.index, "dynamic-code", "eval / new Function");
  for (const mod of BAD_IMPORTS) {
    if (new RegExp("(?:from\\s+|import\\s*\\(\\s*|require\\s*\\(\\s*)[\"'`]" + mod + "[\"'`]").test(code)) {
      const i = code.indexOf(mod);
      add(i, "import", mod + " is not allowed in a check");
    }
  }
  if (/(?:from\s+|import\s*\(\s*|require\s*\(\s*)["'`][^"'`]*cleanup(?:\.mjs)?["'`]/.test(code)) {
    add(code.search(/cleanup/), "imports-cleanup", "only the runner for cleanup may import cleanup.mjs, not a check");
  }
  return v.sort((a, b) => a.line - b.line);
}
