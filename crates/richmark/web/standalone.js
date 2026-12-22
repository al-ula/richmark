import { fetchDefaultFonts } from "./fonts.js";

let session;

function openUploadDialog() {
  const input = document.createElement("input");
  input.type = "file";
  input.addEventListener("change", async () => {
    const file = input.files?.[0];
    if (!file) {
      return;
    }
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      session.importFile(file.name, bytes);
    } catch (error) {
      console.error("Failed to read uploaded file:", error);
    }
  });
  input.click();
}

function downloadDocument(name, source) {
  const url = URL.createObjectURL(new Blob([source], { type: "text/markdown;charset=utf-8" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.hidden = true;
  document.body.append(link);
  try {
    link.click();
  } finally {
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 0);
  }
}

async function boot() {
  const status = document.getElementById("loading-status");
  try {
    const [{ createRichmark }, fonts] = await Promise.all([
      import("./session.js"),
      fetchDefaultFonts(),
    ]);
    status.textContent = "Initializing WebGPU / WebGL2 renderer...";
    session = await createRichmark({
      fonts,
      restoreWorkspace: true,
      uploadDocument: openUploadDialog,
      downloadDocument,
    });
    window.richmark = Object.freeze({
      query: session.query,
      dispatchCommand: session.dispatch,
      uploadDocument: openUploadDialog,
      downloadDocument,
    });
    window.addEventListener("pagehide", () => session.flush());
    document.getElementById("loading").remove();
  } catch (error) {
    console.error("Failed to start Richmark web app:", error);
    document.getElementById("loading-spinner").hidden = true;
    status.textContent = `Failed to start Richmark: ${error?.message || error}`;
    status.classList.add("error");
  }
}

boot();
