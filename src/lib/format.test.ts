import { expect, test } from "bun:test";
import type { Origin } from "./api";
import { answer, fromMailto, group, initials, links, tree } from "./format";

const now = new Date(2026, 11, 28, 0, 30).getTime();
const at = (...d: [number, number, number, number]) => new Date(...d).getTime() / 1000;
const p = (addr: string, name = "") => ({ addr, name });
const o: Origin = { from: p("ann@x.test", 'Ann "A" B'), reply_to: [], to: [p("me@x.test"), p("bob@x.test")], cc: [p("BOB@x.test"), p("cy@x.test")], subject: "Hi", date: 0, text: "a\r\n> b\r\n", files: 0 };
const me = { id: 1, email: "Me@x.test" };

test("headings follow the calendar, not 24 hour steps", () => {
  expect(group(at(2026, 11, 27, 23), now)).toBe("Yesterday");
  expect(group(at(2026, 11, 28, 0), now)).toBe("Today");
  expect(group(at(2026, 10, 2, 9), now)).toBe("November 2026");
});

test("replies reach the right people", () => {
  expect(answer("reply", o, 5, me).draft).toMatchObject({ to: '"Ann A B" <ann@x.test>', cc: "", subject: "Re: Hi", reply_to: 5 });
  expect(answer("all", o, 5, me).draft.cc).toBe("bob@x.test, cy@x.test");
  expect(answer("reply", { ...o, reply_to: [p("list@x.test")] }, 5, me).draft.to).toBe("list@x.test");
  expect(answer("reply", { ...o, from: p("me@x.test"), to: [p("bob@x.test")] }, 5, me).draft.to).toBe("bob@x.test");
  expect(answer("reply", { ...o, subject: "AW: Hi" }, 5, me).draft.subject).toBe("AW: Hi");
  expect(answer("reply", o, 5, me).quote).toMatchObject({ id: 5, forward: false, intro: expect.stringContaining("Ann \"A\" B wrote:") });
  expect(answer("forward", o, 5, me).draft).toMatchObject({ to: "", reply_to: null, subject: "Fwd: Hi" });
});

test("links are found without swallowing punctuation", () => {
  expect(links("see https://a.test/x?y=1. ok").map((l) => l.url ?? l.text)).toEqual(["see ", "https://a.test/x?y=1", ". ok"]);
  expect(links("javascript:x")).toEqual([{ text: "javascript:x" }]);
});

test("mailto cannot add a hidden recipient", () => {
  expect(fromMailto("mailto:a%40x.test?subject=Hi%20you&bcc=evil@x.test", 1)).toMatchObject({ to: "a@x.test", subject: "Hi you", bcc: "" });
});

test("initials", () => {
  expect([initials("Tomas Reve"), initials("ann@x.test"), initials("!!")]).toEqual(["TR", "AX", "?"]);
});

test("archives become folders", () => {
  const e = (index: number, path: string, folder = false) => ({ index, path, size: 1, folder });
  const root = tree([e(0, "b/c/2.txt"), e(1, "b/c/10.txt"), e(2, "b", true), e(3, "a.txt"), e(4, "empty", true)]);
  expect(root.folders.map((f) => f.name)).toEqual(["b", "empty"]);
  expect(root.files.map((f) => f.index)).toEqual([3]);
  expect(root.folders[0]!.folders[0]!.files.map((f) => f.name)).toEqual(["2.txt", "10.txt"]);
});
