import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { setImmediate } from "node:timers/promises";
import { runInNewContext } from "node:vm";

const assets = new URL("../crates/zornu-server/src/", import.meta.url);
const html = await readFile(new URL("credential-form.html", assets), "utf8");
const script = await readFile(new URL("credential-form.js", assets), "utf8");
const pathname = "/api/credentials/prompts/test-ticket";

class Element {
  children = [];
  textContent = "";
  listeners = new Map();
  append(child) { this.children.push(child); }
  addEventListener(event, callback) { this.listeners.set(event, callback); }
  set innerHTML(_) { assert.fail("Credential metadata must be rendered as text"); }
}

function openForm() {
  const elements = new Map();
  for (const match of html.matchAll(/<[a-z][\w-]*\b([^>]*\bid="([^"]+)"[^>]*)>([^<]*)/gi)) {
    const [, attributes, id, content] = match;
    const element = new Element();
    element.hidden = /\bhidden\b/.test(attributes);
    element.disabled = /\bdisabled\b/.test(attributes);
    element.textContent = content.trim();
    elements.set(id, element);
  }
  const get = id => elements.get(id);
  const requests = [];
  const beforeInput = [];
  const definition = Promise.withResolvers();
  const window = {};
  runInNewContext(script, {
    document: {
      getElementById: get,
      createElement(tag) {
        if (tag === "input") {
          beforeInput.push({
            scope: get("scope").textContent,
            visible: !get("handshake").hidden,
            host: get("target-host").textContent,
            field: get("target-field").textContent,
            url: get("target-url").textContent,
          });
        }
        return new Element();
      },
    },
    fetch(url, options) {
      requests.push({ url, options });
      if (url === pathname + "/definition") return definition.promise;
      assert.equal(url, pathname);
      return Promise.resolve({ ok: true, json: async () => ({ status: "verified" }) });
    },
    location: { pathname, origin: "http://127.0.0.1" }, URL, parent: window, window,
  });
  return {
    get, beforeInput, requests,
    async resolve(body) {
      definition.resolve({ ok: body !== null, json: async () => body });
      await setImmediate();
    },
  };
}

test("shows the one field, receiving host and full address before credential entry", async () => {
  const { get, beforeInput, requests, resolve } = openForm();
  assert.equal(get("form").hidden, true);
  assert.equal(get("save").disabled, true);
  assert.equal(get("fields").children.length, 0);
  const host = "xn--bcher-kva.example:8443";
  const url = `https://${host}/v1/verify?path=${"a".repeat(1024)}%2Fend&label=%3Ctag%3E`;
  const display = "<img src=x> Demo";
  await resolve({ display_name: display, fields: ["LOCAL_ACCOUNT", "TOKEN"],
    handshake: { field: "TOKEN", header: "aUtHoRiZaTiOn", url } });

  assert.equal(get("heading").textContent, display + " · 设置访问密钥");
  assert.equal(beforeInput.length, 2);
  for (const consent of beforeInput) {
    assert.deepEqual(consent, {
      scope: get("scope").textContent, visible: true, host, field: "TOKEN", url,
    });
    assert.match(consent.scope, /只会.*发送所列字段/);
  }
  assert.match(get("target-header").textContent, /aUtHoRiZaTiOn.*Bearer/);
  assert.equal(get("form").hidden, false);
  assert.equal(get("save").disabled, false);
  assert.equal(get("save").textContent, "验证并保存");
  const labels = get("fields").children;
  assert.deepEqual(labels.map(label => label.textContent), ["LOCAL_ACCOUNT", "TOKEN"]);
  assert.ok(labels.every(label => label.children[0].type === "password"));
  labels[0].children[0].value = "local-only-fixture";
  labels[1].children[0].value = "synthetic-token";
  await get("form").listeners.get("submit")({ preventDefault() {} });
  assert.deepEqual(requests.map(request => request.url), [pathname + "/definition", pathname]);
  assert.deepEqual(JSON.parse(requests[1].options.body), {
    LOCAL_ACCOUNT: "local-only-fixture", TOKEN: "synthetic-token",
  });
  assert.ok(labels.every(label => label.children[0].value === ""));
});

test("shows local-only storage before entry when the service has no verification request", async () => {
  const { get, beforeInput, requests, resolve } = openForm();
  await resolve({ display_name: "本机服务", fields: ["KEY"], handshake: null });
  assert.equal(beforeInput.length, 1);
  assert.match(beforeInput[0].scope, /仅.*本机系统密钥库/);
  assert.equal(beforeInput[0].visible, false);
  assert.equal(beforeInput[0].url, "");
  assert.equal(get("form").hidden, false);
  assert.equal(get("save").textContent, "保存");
  assert.deepEqual(requests.map(request => request.url), [pathname + "/definition"]);
});

test("keeps inputs unavailable and explains an expired definition", async () => {
  const { get, beforeInput, resolve } = openForm();
  await resolve(null);
  assert.equal(beforeInput.length, 0);
  assert.equal(get("form").hidden, true);
  assert.equal(get("save").disabled, true);
  assert.equal(get("scope").hidden, true);
  assert.match(get("status").textContent, /填写链接已失效/);
});
