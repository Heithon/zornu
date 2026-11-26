"use strict";
const form = document.getElementById("form");
const save = document.getElementById("save");
const status = document.getElementById("status");
const sources = new Map();
async function load() {
  const response = await fetch(location.pathname + "/definition", {cache:"no-store"});
  if (!response.ok) throw new Error("填写链接已失效，请重新发起录入。");
  const definition = await response.json();
  document.getElementById("heading").textContent = definition.display_name + " · 设置访问密钥";
  for (const field of definition.fields) {
    const label = document.createElement("label");
    label.textContent = field;
    const input = document.createElement("input");
    input.type = "password";
    input.required = true;
    input.autocomplete = "off";
    label.append(input);
    document.getElementById("fields").append(label);
    sources.set(field,input);
  }
  save.disabled = false;
}
load().catch(error => { status.textContent = error.message; });
form.addEventListener("submit", async event => {
  event.preventDefault();
  save.disabled = true;
  try {
    const body = JSON.stringify(Object.fromEntries(Array.from(sources, ([k,v]) => [k,v.value])));
    for (const input of sources.values()) input.value = "";
    const response = await fetch(location.pathname, {method:"POST",headers:{"Content-Type":"application/json","X-Zornu-UI":"1"},body});
    if (!response.ok) throw new Error("验证失败，请检查凭据或重新发起录入。");
    status.textContent = "密钥已验证并保存，可以关闭此页。";
    form.hidden = true;
    if (parent !== window) parent.postMessage("zornu-credential-saved",location.origin);
  } catch (error) {
    status.textContent = error.message;
    save.disabled = false;
  }
});
