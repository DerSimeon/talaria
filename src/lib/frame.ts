/** Mail and Markdown sit in frames without scripts, which keep key presses to themselves. This passes
    them on, so shortcuts work after a click into the text. Scrolling and copying stay in the frame. */
export function passKeys(frame: HTMLIFrameElement) {
  frame.contentDocument?.addEventListener("keydown", (e) => {
    if (e.key.startsWith("Arrow") || (e.ctrlKey && ["c", "a"].includes(e.key.toLowerCase()))) return;
    const { key, ctrlKey, altKey, metaKey, shiftKey } = e;
    if (!frame.dispatchEvent(new KeyboardEvent("keydown", { key, ctrlKey, altKey, metaKey, shiftKey, bubbles: true, cancelable: true }))) e.preventDefault();
  });
}
