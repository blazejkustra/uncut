"use strict";
(() => {
  const refuse = (message) => () => {
    throw new Error(message);
  };
  Math.random = refuse('Math.random() differs on every run: use random(seed) from "uncut"');
  Object.freeze(Math);

  const makers = [function () {}, function* () {}, async function () {}, async function* () {}];
  for (const maker of makers) {
    Object.defineProperty(Object.getPrototypeOf(maker), "constructor", { value: undefined });
  }
  for (const name of ["eval", "Function", "Atomics", "SharedArrayBuffer", "WeakRef", "FinalizationRegistry"]) {
    delete globalThis[name];
  }
  const missing = {
    "draw everything from t": ["Date", "performance", "setTimeout", "setInterval", "requestAnimationFrame"],
    "a graphic can't reach the network": ["fetch", "XMLHttpRequest", "WebSocket"],
    "return nodes instead": ["document", "window", "canvas"],
    'import what you need from "uncut"': ["require", "process"],
  };
  for (const [advice, names] of Object.entries(missing)) {
    for (const name of names) {
      const get = refuse(`${name} doesn't exist here: ${advice}`);
      Object.defineProperty(globalThis, name, { get });
    }
  }

  const MOST_ITEMS = 5_000_000;
  const constant = new Set(["constructor", "at", "push", "pop", "keys", "values", "entries"]);
  const { apply } = Reflect;
  const { isArray, prototype } = Array;
  const limited = (own, name) =>
    ({
      [name](...given) {
        if (!isArray(this)) throw new TypeError(`${name}() works on arrays only`);
        if (this.length > MOST_ITEMS) throw new RangeError(`the array has more than ${MOST_ITEMS} items`);
        return apply(own, this, given);
      },
    })[name];
  for (const name of Object.getOwnPropertyNames(prototype)) {
    const own = prototype[name];
    if (typeof own !== "function" || constant.has(name)) continue;
    Object.defineProperty(prototype, name, { value: limited(own, name) });
  }
})();
