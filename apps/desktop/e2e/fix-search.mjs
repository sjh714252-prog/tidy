// 0.18.1: the search window must not wait for the NAS or for a long apply.
//   A. no NAS set up → the NAS is never asked ("NAS 찾는 중…" never shows)
//   B. while a long job holds the app lock (a plan being applied), search
//      still answers (it reads through its own connection)
//   C. a slow search shows [중단]; clicking it stops waiting; Esc does too
//   D. ✕ closes the window (stops whatever is running)
//   F. (0.21.0) groups: 파일 이름 → 폴더 → 내용에만 있음, 📄/📁 marks, a
//      folder row's preview, the resize grip
//   G. (0.21.1) a file / folder deleted in Explorer leaves the list (and
//      the index) on the next search
//   H. (0.21.2) a whole tree moved in Explorer: more stale hits than three
//      pages — the real files below still show, with a note
//   E. (0.19.1) a search that would never end (huge index) stops in the
//      app: by stop_search ([중단]·Esc·✕ send it), and by a newer query,
//      which then answers at once instead of queueing behind it
// Fixtures: fix-search.setup.mjs.
//
// Run: S=/tmp/tidy-e2e bash e2e/run-headless.sh fix-search
import { chromium } from "playwright";
import fs from "node:fs";
import path from "node:path";
import { bridge, sleep, waitFor } from "./lib.mjs";

const T = process.env.T;
const S = process.env.S;
const DESK = path.join(T, "바탕 화면");
const ORG = path.join(T, "정리");
const SHOT = path.join(S, "shots");
fs.mkdirSync(SHOT, { recursive: true });

const results = [];
let foot2;
const ok = (step, what, pass, note = "") => {
  results.push({ step, what, pass, note });
  console.log(`${pass ? "PASS" : "FAIL"} [${step}] ${what} ${note}`);
};

const browser = await chromium.launch();
const ctx = await browser.newContext({ viewport: { width: 900, height: 560 } });

// A file to find: the rule moves it to 정리/문서 and indexes it.
const QUOTE = path.join(ORG, "문서", "가람정보 AI 활용 견적서.txt");
fs.writeFileSync(path.join(DESK, "가람정보 AI 활용 견적서.txt"), "가람정보 AI 활용 방안 견적");
ok("0", "파일이 정리/문서로 옮겨짐", await waitFor(() => fs.existsSync(QUOTE), 30000));
await waitFor(async () => (await bridge("search", { query: "견적서", limit: 5 })).length > 0, 20000);

const s = await ctx.newPage();
const nasCalls = [];
const stopCalls = [];
s.on("request", (r) => {
  if (r.url().includes("/invoke/nas_search")) nasCalls.push(r.url());
  if (r.url().includes("/invoke/stop_search")) stopCalls.push(r.url());
});
await s.goto("http://localhost:1420/#/search");
await s.waitForSelector(".search-input");
await sleep(800);
const input = s.locator(".search-input");
const foot = s.locator(".search-foot");
foot2 = async () => (await foot.innerText()).replace(/\n/g, " ");
const rows = s.locator(".results li[data-i]");

// A. no NAS configured
{
  ok("A", "설정된 NAS 없음", (await bridge("nas_names")).length === 0);
  let sawNas = false;
  await input.fill("견적서");
  const end = Date.now() + 2500;
  while (Date.now() < end) {
    if ((await foot.innerText()).includes("NAS")) sawNas = true;
    await sleep(100);
  }
  ok("A", "결과가 나옴", (await rows.count()) > 0);
  ok("A", "'NAS 찾는 중…' 안 보임", !sawNas, (await foot.innerText()).replace(/\n/g, " "));
  ok("A", "NAS에 묻지 않음", nasCalls.length === 0, `${nasCalls.length}번`);
}

// B. a long job holds the app lock (stands in for applying a big plan)
{
  await input.fill("");
  await bridge("debug_hold_lock", { which: "app", ms: 8000 });
  await sleep(300);
  const t0 = Date.now();
  await input.fill("AI 활용");
  const found = await waitFor(async () => (await rows.count()) > 0, 5000, 100);
  ok("B", "앱이 바쁜 동안에도 검색 결과가 바로 나옴", found, `${Date.now() - t0}ms`);
  await s.screenshot({ path: path.join(SHOT, "fix-search-B.png") });
  await sleep(8000);
}

// C. a slow search: [중단], then Esc
{
  await input.fill("");
  await bridge("debug_hold_lock", { which: "search", ms: 6000 });
  await sleep(200);
  await input.fill("견적");
  const stop = s.locator("[data-testid=search-stop]");
  ok("C", "검색 중에 [중단] 버튼", await waitFor(async () => (await stop.count()) > 0, 3000, 100));
  await s.screenshot({ path: path.join(SHOT, "fix-search-C1.png") });
  await stop.click();
  await sleep(200);
  const txt = (await foot.innerText()).replace(/\n/g, " ");
  ok("C", "중단 뒤 '검색 중…' 사라짐", !txt.includes("검색 중…") && txt.includes("검색 멈춤"), txt);
  ok("C", "멈춘 안내", (await s.locator("[data-testid=search-empty]").innerText()).includes("멈췄"));
  await sleep(6500);
  ok("C", "늦게 온 답은 버림", (await rows.count()) === 0);
  await s.screenshot({ path: path.join(SHOT, "fix-search-C2.png") });

  // Esc stops a running search (does not clear the query)
  await bridge("debug_hold_lock", { which: "search", ms: 4000 });
  await sleep(200);
  await input.fill("견적서");
  await waitFor(async () => (await stop.count()) > 0, 3000, 100);
  await input.press("Escape");
  await sleep(200);
  ok("C", "Esc = 검색 중단 (검색어는 그대로)", (await stop.count()) === 0 && (await input.inputValue()) === "견적서");
  await sleep(4500);
  // Typing again searches again
  await input.fill("견적서 ");
  ok("C", "검색어를 고치면 다시 찾음", await waitFor(async () => (await rows.count()) > 0, 5000, 100));
}

// E. (0.19.1) the app's search really stops (a stand-in for a search
// over a huge index that would run for hours)
{
  const ended = () => bridge("debug_endless_result", {});
  // [중단] / Esc / ✕ → stop_search stops it in the app
  await bridge("debug_endless_search", {});
  await sleep(500);
  ok("E", "끝나지 않는 검색이 돌고 있음", (await ended()) === null);
  await bridge("stop_search", {});
  ok("E", "stop_search로 앱의 검색이 멈춤", await waitFor(async () => (await ended()) === "검색을 멈췄습니다", 3000, 50));
  // A newer query stops the one still running and answers at once
  await input.fill("");
  await sleep(300);
  await bridge("debug_endless_search", {});
  await sleep(300);
  const t1 = Date.now();
  await input.fill("가람정보");
  const found = await waitFor(async () => (await rows.count()) > 0, 5000, 50);
  ok("E", "새 검색어가 앞 검색을 멈추고 바로 답함", found && Date.now() - t1 < 3000, `${Date.now() - t1}ms`);
  ok("E", "앞 검색은 멈춤", (await ended()) === "검색을 멈췄습니다");
  // The [중단] button tells the app too (C above clicked it)
  ok("E", "[중단]·Esc가 앱에 stop_search를 보냄", stopCalls.length >= 2, `${stopCalls.length}번`);
  await s.screenshot({ path: path.join(SHOT, "fix-search-E.png") });
}

// F. (0.21.0) files by name, then folders, then body-only files
{
  fs.mkdirSync(path.join(ORG, "가람 사업자 서류"), { recursive: true });
  fs.writeFileSync(path.join(ORG, "가람 사업자 서류", "등록증 사본.txt"), "등록 번호 확인용");
  fs.writeFileSync(path.join(ORG, "문서", "사업자등록증.txt"), "등록증");
  fs.writeFileSync(path.join(ORG, "문서", "회의 메모.txt"), "다음 주 사업자 번호 확인");
  await bridge("index_now", {});
  const indexed = await waitFor(
    async () => (await bridge("search_folders", { query: "사업자", limit: 10 })).length > 0 &&
      (await bridge("search", { query: "사업자", limit: 10 })).length >= 2,
    30000,
  );
  ok("F", "새 파일·폴더가 인덱스에 들어감", indexed);
  await input.fill("");
  await sleep(200);
  await input.fill("사업자");
  await waitFor(async () => (await s.locator("[data-testid=group-folder]").count()) > 0, 5000, 100);
  const heads = await s.locator(".results li.group-head").evaluateAll((els) => els.map((e) => e.dataset.testid));
  ok("F", "묶음 순서 = 파일 이름 → 폴더 → 내용에만 있음", JSON.stringify(heads) === JSON.stringify(["group-name", "group-folder", "group-body"]), JSON.stringify(heads));
  const kinds = await rows.evaluateAll((els) => els.map((e) => e.dataset.kind));
  const firstFolder = kinds.indexOf("folder");
  ok("F", "파일 이름 줄 다음에 폴더 줄", firstFolder > 0 && kinds.slice(0, firstFolder).every((k) => k === "file"), kinds.join(","));
  const folderRow = rows.nth(firstFolder);
  const ftxt = await folderRow.innerText();
  ok("F", "폴더 줄: 📁 + 이름 + 파일 수", ftxt.includes("📁") && ftxt.includes("가람 사업자 서류") && ftxt.includes("파일 1"), ftxt.replace(/\n/g, " "));
  ok("F", "파일 줄: 📄", (await rows.first().innerText()).includes("📄"));
  const bodyNames = (await rows.allInnerTexts()).slice(firstFolder + 1).join(" ");
  ok("F", "본문에만 있는 파일은 맨 뒤", bodyNames.includes("회의 메모.txt"), bodyNames.replace(/\n/g, " "));
  await folderRow.hover();
  const note = await s.locator("[data-testid=folder-note]").innerText().catch(() => "");
  ok("F", "폴더를 고르면 오른쪽에 폴더 안내·열기 버튼", note.includes("폴더") && (await s.locator(".preview").innerText()).includes("폴더 열기"), note);
  const foot = await foot2();
  ok("F", "아래줄 = 파일 N건 · 폴더 N개", /파일 \d+건 · 폴더 1개/.test(foot), foot);
  ok("F", "크기 조절 손잡이", await s.locator("[data-testid=search-grip]").isVisible());
  await s.screenshot({ path: path.join(SHOT, "fix-search-F.png") });
}

// G. (0.21.1) deleted outside Tidy → gone from the list and the index
{
  fs.rmSync(path.join(ORG, "문서", "사업자등록증.txt"));
  fs.rmSync(path.join(ORG, "가람 사업자 서류"), { recursive: true });
  await input.fill("");
  await sleep(200);
  await input.fill("사업자");
  await waitFor(async () => (await rows.count()) > 0, 5000, 100);
  await sleep(800);
  const names = (await rows.allInnerTexts()).join(" | ").replace(/\n/g, " ");
  ok("G", "지운 파일은 목록에 없음", !names.includes("사업자등록증.txt"), names);
  ok("G", "지운 폴더는 목록에 없음", (await s.locator("[data-testid=group-folder]").count()) === 0, names);
  ok("G", "남은 파일은 그대로", names.includes("회의 메모.txt"), names);
  const db = await bridge("search", { query: "사업자등록증", limit: 10 });
  ok("G", "인덱스에서도 빠짐", db.length === 0, JSON.stringify(db.map((h) => h.name)));
  await s.screenshot({ path: path.join(SHOT, "fix-search-G.png") });
}

// H. (0.21.2) a folder of 200 name matches moved in Explorer: the first
// pages are all stale; the search keeps dropping them until real files
// show (0.21.1 stopped after three pages and showed "파일 0건")
{
  const OLD = path.join(ORG, "특부가사업자");
  fs.mkdirSync(OLD, { recursive: true });
  for (let i = 0; i < 200; i++) fs.writeFileSync(path.join(OLD, `사업자 신고 ${String(i).padStart(3, "0")}.txt`), `신고 ${i}`);
  await bridge("index_now", {});
  ok("H", "200개가 인덱스에 들어감", await waitFor(async () => (await bridge("search", { query: "사업자 신고", limit: 300 })).length >= 200, 60000));
  const NEW = path.join(ORG, "기타", "특부가사업자");
  fs.mkdirSync(path.dirname(NEW), { recursive: true });
  fs.renameSync(OLD, NEW);
  await input.fill("");
  await sleep(200);
  await input.fill("사업자");
  await waitFor(async () => (await rows.count()) > 0, 10000, 100);
  await sleep(500);
  const names = (await rows.allInnerTexts()).join(" | ").replace(/\n/g, " ");
  ok("H", "옮겨 간 파일 200개 아래의 진짜 파일이 나옴", names.includes("회의 메모.txt"), names.slice(0, 200));
  const f = await foot2();
  ok("H", "아래줄에 '없어진 파일 N개 뺌'", /없어진 파일 \d+개 뺌/.test(f), f);
  await s.screenshot({ path: path.join(SHOT, "fix-search-H.png") });
  await bridge("index_now", {});
  const found = await waitFor(async () => (await bridge("search", { query: "사업자 신고", limit: 300 })).length >= 200, 60000);
  await input.fill("");
  await sleep(200);
  await input.fill("사업자");
  await waitFor(async () => (await rows.count()) > 0, 10000, 100);
  const after = (await rows.allInnerTexts()).join(" | ");
  ok("H", "다시 훑은 뒤 새 자리의 파일이 나옴", found && after.includes("사업자 신고"), after.slice(0, 120).replace(/\n/g, " "));
}

// D. ✕ closes the window
{
  const close = s.locator("[data-testid=search-close]");
  ok("D", "닫기 ✕ 버튼 보임", await close.isVisible());
  await s.screenshot({ path: path.join(SHOT, "fix-search-D.png") });
  await close.click();
  await sleep(300);
  const hidden = await s.evaluate(() => window.__tidyHidden ?? 0);
  ok("D", "✕ 누르면 창 숨김", hidden > 0, `${hidden}번`);
}

await browser.close();
const failed = results.filter((r) => !r.pass);
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
