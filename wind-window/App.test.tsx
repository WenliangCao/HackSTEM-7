// This file only drives the Rust root; it is not part of the application UI.
import { expect, open, test } from "nsh/test";

test("opens the sample list and returns from a station forecast", async () => {
  const app = await open(".");
  expect(app.texts()).toContain("风场预报");
  expect(app.texts()).toContain("技术演示 · 不用于现场安全决策");
  expect(app.texts()).toContain("9.4 m/s");
  await app.press("label:北海海上风场");
  expect(app.texts()).toContain("72 小时风速摘要");
  expect(app.texts()).toContain("轮毂高度 · 120 m");
  expect(app.texts()).toContain("9.4 m/s");
  await app.press("label:返回风场");
  expect(app.texts()).toContain("风场预报");
});

test("changes units and height in the list and detail", async () => {
  const app = await open(".");
  await app.press("label:设置");
  await app.press("label:km/h");
  expect(app.texts()).toContain("当前单位：km/h");
  await app.press("label:80 m");
  expect(app.texts()).toContain("当前高度：80 m");
  await app.press("label:风场");
  expect(app.texts()).toContain("29.5 km/h");
  await app.press("label:北海海上风场");
  expect(app.texts()).toContain("轮毂高度 · 80 m");
  expect(app.texts()).toContain("29.5 km/h");
});

test("switches to a distinct synthetic source and opens the about sheet", async () => {
  const app = await open(".");
  await app.press("label:设置");
  await app.press("label:离线演示快照");
  expect(app.texts()).toContain("当前来源：离线演示快照");
  await app.press("label:关于演示数据…");
  await app.waitFor("label:关闭");
  expect(app.texts()).toContain("关于演示数据");
  await app.press("label:关闭");
  await app.press("label:风场");
  expect(app.texts()).toContain("离线演示快照 · 快照 v1 · 2026-11-16");
  expect(app.texts()).toContain("7.4 m/s");
});
