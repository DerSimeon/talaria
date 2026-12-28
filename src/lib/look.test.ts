import { expect, test } from "bun:test";

// The Svelte compiler is not part of the test run. Plain objects do here.
Object.assign(globalThis, { $state: Object.assign((x: unknown) => x, { snapshot: (x: unknown) => x }), window: { __LOOK__: { keys: { star: "z" } }, setTimeout: () => 0, innerWidth: 1400 }, innerWidth: 1400, addEventListener: () => {}, matchMedia: () => ({ matches: false, addEventListener: () => {} }) });
const { fit, keyOf, look, read, set, setKey, shortcutFor, usable } = await import("./look.svelte");

test("saved settings are only taken over where they make sense", () => {
  const all = read({ accounts: "menu", mail: "sideways", theme: 3, tint: false, faces: "no", hover: ["star", "format disk", "archive"], keys: { archive: "y", trash: "Enter", bogus: "q" }, extra: 1 });
  expect(all).toMatchObject({ accounts: "menu", mail: "right", theme: "system", tint: false, faces: true, hover: ["archive", "star"], keys: { archive: "y" } });
  expect("extra" in all).toBe(false);
  for (const odd of [null, 7, "x", [], { keys: null, hover: {} }]) expect(read(odd)).toEqual(read(undefined));
});

test("changed shortcuts are there after a restart", () => expect(shortcutFor("z")).toBe("star"));

test("no shortcut is lost when keys are changed", () => {
  setKey("archive", "j");
  expect([keyOf("archive"), keyOf("next"), shortcutFor("J"), shortcutFor("e")]).toEqual(["j", "e", "archive", "next"]);
  setKey("next", "j");
  expect([keyOf("archive"), keyOf("next")]).toEqual(["e", "j"]);
  set({ keys: {} });
  expect(shortcutFor("#")).toBe("trash");
  expect(["a", "?", "é", "1"].every(usable)).toBe(true);
  expect(["A", " ", "", "Enter", "F5"].some(usable)).toBe(false);
});

test("the layout fits the window", () => {
  expect(fit()).toEqual({ accounts: "rail", folders: "tabs", mail: "right", rows: "two" });
  look.mail = "below";
  expect(fit().rows).toBe("one");
});
