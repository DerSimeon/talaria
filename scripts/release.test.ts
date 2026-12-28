import { expect, test } from "bun:test";
import { notes } from "./release";

const log = "# Changelog\n\nIntro\n\n## 0.10.0\n\n- New\n\n### Fixed\n- Old bug\n\n## 0.1.0\r\n\r\n- First\r\n";

test("release notes come from exactly one version", () => {
  expect(notes(log, "0.10.0")).toBe("- New\n\n### Fixed\n- Old bug");
  expect(notes(log, "0.1.0")).toBe("- First");
  expect(() => notes(log, "0.1")).toThrow();
  expect(() => notes("## 1.0.0\n\n## 0.9.0\n- x", "1.0.0")).toThrow();
});
