// Runs in every frame before the page's own scripts, and tells Patchwork what WebKit does not: what
// the page logs, throws and requests, and where it goes without loading.
(() => {
  const port = window.webkit?.messageHandlers?.patchwork;
  if (!port) return;
  const post = port.postMessage.bind(port);
  const { stringify } = JSON;
  const say = (method, params) => {
    try {
      post(stringify([method, params]));
    } catch {
      // What cannot be said must not disturb the page.
    }
  };

  const described = (error) => {
    const name = error.name || "Error";
    const head = error.message ? name + ": " + error.message : name;
    return error.stack ? head + "\n" + error.stack : head;
  };
  const isError = (value) =>
    value instanceof Error || (typeof DOMException === "function" && value instanceof DOMException);
  const shown = (value) => {
    if (value === null) return { type: "object", value: null };
    const type = typeof value;
    if (type === "string" || type === "boolean" || Number.isFinite(value)) return { type, value };
    if (type !== "object") return { type, description: String(value) };
    if (isError(value)) return { type, description: described(value) };
    let description;
    try {
      description = value instanceof Node ? "" : stringify(value);
    } catch {
      // It refers to itself.
    }
    return { type, description: description || Object.prototype.toString.call(value) };
  };

  const kinds = { debug: "debug", error: "error", info: "info", log: "log", warn: "warning" };
  for (const [name, type] of Object.entries(kinds)) {
    const own = console[name];
    console[name] = function (...args) {
      say("Runtime.consoleAPICalled", { type, args: args.map(shown) });
      return own.apply(this, args);
    };
  }

  const threw = (text, error) =>
    say("Runtime.exceptionThrown", {
      exceptionDetails: {
        text,
        exception: { description: isError(error) ? described(error) : String(error) },
      },
    });
  addEventListener(
    "error",
    (event) => {
      if (event instanceof ErrorEvent) {
        threw("Uncaught", event.error ?? event.message);
        return;
      }
      const url = event.target?.currentSrc || event.target?.src || event.target?.href;
      if (url) {
        say("Log.entryAdded", {
          entry: { level: "error", text: "Failed to load resource", url: String(url) },
        });
      }
    },
    true,
  );
  addEventListener("unhandledrejection", (event) => threw("Uncaught (in promise)", event.reason));

  const frame = Math.random().toString(36).slice(2);
  let made = 0;
  const asked = (method, url, type) => {
    made += 1;
    const requestId = frame + "-" + made;
    let whole = String(url);
    try {
      whole = new URL(whole, document.baseURI).href;
    } catch {
      // It is told as the page wrote it.
    }
    say("Network.requestWillBeSent", {
      requestId,
      request: { method: String(method).toUpperCase(), url: whole },
      type,
    });
    return requestId;
  };
  const answered = (requestId, status) =>
    say("Network.responseReceived", { requestId, response: { status } });
  const failed = (requestId, errorText) => say("Network.loadingFailed", { requestId, errorText });

  const ownFetch = window.fetch;
  if (ownFetch) {
    window.fetch = function (input, init) {
      const isRequest = input instanceof Request;
      const requestId = asked(
        init?.method ?? (isRequest ? input.method : "GET"),
        isRequest ? input.url : input,
        "Fetch",
      );
      const answer = ownFetch.apply(this, arguments);
      answer.then(
        (response) => answered(requestId, response.status),
        (error) => failed(requestId, String(error?.message ?? error)),
      );
      return answer;
    };
  }

  const requests = new WeakMap();
  const { open, send } = XMLHttpRequest.prototype;
  XMLHttpRequest.prototype.open = function (method, url) {
    requests.set(this, [method, url]);
    return open.apply(this, arguments);
  };
  XMLHttpRequest.prototype.send = function () {
    const request = requests.get(this);
    if (request) {
      const requestId = asked(request[0], request[1], "XHR");
      this.addEventListener("load", () => answered(requestId, this.status), { once: true });
      for (const kind of ["error", "abort", "timeout"]) {
        this.addEventListener(kind, () => failed(requestId, kind), { once: true });
      }
    }
    return send.apply(this, arguments);
  };

  const types = { css: "Stylesheet", iframe: "Document", img: "Image", link: "Stylesheet", script: "Script" };
  try {
    new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) {
        const by = entry.initiatorType;
        if (by === "fetch" || by === "xmlhttprequest") continue;
        const requestId = asked("GET", entry.name, types[by] ?? "Other");
        if (entry.responseStatus) answered(requestId, entry.responseStatus);
      }
    }).observe({ type: "resource", buffered: true });
  } catch {
    // This WebKit does not tell of resources.
  }

  if (window === window.top) {
    const moved = () => say("Page.navigatedWithinDocument", { url: location.href });
    for (const name of ["pushState", "replaceState"]) {
      const own = history[name];
      history[name] = function () {
        const done = own.apply(this, arguments);
        moved();
        return done;
      };
    }
    addEventListener("popstate", moved);
    addEventListener("hashchange", moved);
  }
})();
