import * as pdfjs from "pdfjs-dist";
import worker from "pdfjs-dist/build/pdf.worker.min.mjs?url";

pdfjs.GlobalWorkerOptions.workerSrc = worker;
/** Fonts and decoders, copied by vite.config.ts. */
const parts = new URL(import.meta.env.DEV ? "/node_modules/pdfjs-dist/" : "/pdf/", location.href).href;

/** Draws the pages into `box`, each when it comes near. Scripts inside the file are never run: that
    needs a part of pdf.js that is not included. Returns how to stop. */
export function showPdf(data: ArrayBuffer, box: HTMLElement, failed: (e: unknown) => void) {
  const task = pdfjs.getDocument({
    data, cMapUrl: `${parts}cmaps/`, standardFontDataUrl: `${parts}standard_fonts/`, wasmUrl: `${parts}wasm/`, iccUrl: `${parts}iccs/`,
    // A page may claim to be a picture of any size.
    maxImageSize: 60_000_000,
  });
  let stopped = false;
  let watch: IntersectionObserver | undefined;
  (async () => {
    const pdf = await task.promise;
    const first = (await pdf.getPage(1)).getViewport({ scale: 1 });
    if (stopped) return;
    const width = Math.min(box.clientWidth - 32, 900);
    const running = new Map<Element, pdfjs.RenderTask>();
    async function draw(at: HTMLElement) {
      const page = await pdf.getPage(+at.dataset.page!);
      if (stopped || at.firstChild || !at.dataset.near) return;
      const viewport = page.getViewport({ scale: width / page.getViewport({ scale: 1 }).width });
      at.style.height = `${viewport.height}px`;
      const sharp = Math.min(devicePixelRatio, Math.sqrt(24_000_000 / (viewport.width * viewport.height)));
      const canvas = Object.assign(document.createElement("canvas"), { width: viewport.width * sharp, height: viewport.height * sharp });
      canvas.setAttribute("aria-hidden", "true");
      const text = Object.assign(document.createElement("div"), { className: "textLayer" });
      text.style.setProperty("--total-scale-factor", `${viewport.scale}`);
      at.replaceChildren(canvas, text);
      const run = page.render({ canvas, viewport, transform: [sharp, 0, 0, sharp, 0, 0] });
      running.set(at, run);
      await run.promise;
      // Invisible text over the picture, for selecting, copying and screen readers.
      await new pdfjs.TextLayer({ textContentSource: page.streamTextContent(), container: text, viewport }).render();
    }
    watch = new IntersectionObserver((all) => {
      for (const { target, isIntersecting } of all) {
        const at = target as HTMLElement;
        if (isIntersecting) {
          at.dataset.near = "1";
          draw(at).catch((e) => { if (!stopped && e?.name !== "RenderingCancelledException") at.textContent = "This page could not be drawn."; });
        } else {
          delete at.dataset.near;
          running.get(at)?.cancel();
          at.replaceChildren();
        }
      }
    }, { root: box, rootMargin: "800px" });
    for (let n = 1; n <= pdf.numPages; n++) {
      const at = Object.assign(document.createElement("section"), { className: "sheet", ariaLabel: `Page ${n} of ${pdf.numPages}` });
      at.dataset.page = `${n}`;
      at.style.cssText = `width:${width}px;height:${(first.height / first.width) * width}px`;
      box.append(at);
      watch.observe(at);
    }
  })().catch((e) => { if (!stopped) failed(e); });
  return () => { stopped = true; watch?.disconnect(); task.destroy(); };
}
