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
  const handshake = definition.handshake;
  const scope = document.getElementById("scope");
  if (handshake) {
    document.getElementById("target-host").textContent = new URL(handshake.url).host;
    document.getElementById("target-field").textContent = handshake.field;
    document.getElementById("target-header").textContent =
      handshake.header.toLowerCase() === "authorization" ? handshake.header + "（Bearer）" : handshake.header;
    document.getElementById("target-url").textContent = handshake.url;
    scope.textContent = "提交时只会向下方地址发送所列字段。验证通过后，凭据将保存到本机系统密钥库。";
    document.getElementById("handshake").hidden = false;
    save.textContent = "验证并保存";
  } else {
    scope.textContent = "本次录入仅将凭据保存到本机系统密钥库。";
  }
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
  form.hidden = false;
}
load().catch(error => {
  document.getElementById("scope").hidden = true;
  status.textContent = error.message;
});
form.addEventListener("submit", async event => {
  event.preventDefault();
  save.disabled = true;
  try {
    const body = JSON.stringify(Object.fromEntries(Array.from(sources, ([k,v]) => [k,v.value])));
    for (const input of sources.values()) input.value = "";
    const response = await fetch(location.pathname, {method:"POST",headers:{"Content-Type":"application/json","X-Zornu-UI":"1"},body});
    if (!response.ok) throw new Error("录入失败，请重新发起录入。");
    const receipt = await response.json();
    status.textContent = receipt.status === "verified"
      ? "密钥已验证并保存，可以关闭此页。"
      : "密钥已保存，可以关闭此页。";
    form.hidden = true;
    if (parent !== window) parent.postMessage("zornu-credential-saved",location.origin);
  } catch (error) {
    status.textContent = error instanceof TypeError ? "连接已中断，请重新发起录入。" : error.message;
    form.hidden = true;
  }
});
