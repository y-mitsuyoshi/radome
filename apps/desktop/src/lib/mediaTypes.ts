/**
 * Media type helpers shared by the request builder (uploads) and response pane
 * (safe image preview). The image extension table mirrors the Rust backend's
 * `image_mime_for_extension` / `mime_type_for_file_name` table (12 entries).
 */

export const MAX_UPLOAD_BYTES = 16 * 1024 * 1024;

export const IMAGE_MIME_BY_EXTENSION: Readonly<Record<string, string>> = Object.freeze({
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  svg: "image/svg+xml",
  bmp: "image/bmp",
  ico: "image/x-icon",
  avif: "image/avif",
  tiff: "image/tiff",
  tif: "image/tiff",
  apng: "image/apng",
});

/** Extension -> MIME for uploads (image table + common document/archive formats). */
export const UPLOAD_MIME_BY_EXTENSION: Readonly<Record<string, string>> = Object.freeze({
  ...IMAGE_MIME_BY_EXTENSION,
  json: "application/json",
  xml: "application/xml",
  txt: "text/plain",
  csv: "text/csv",
  pdf: "application/pdf",
  zip: "application/zip",
  yaml: "application/yaml",
  yml: "application/yaml",
});

export const DEFAULT_BINARY_MIME_TYPE = "application/octet-stream";

/**
 * Image MIME types that may be rendered inline in an `<img>` preview.
 * `image/svg+xml` is intentionally excluded (active content / XSS risk);
 * SVG responses stay downloadable/hex-inspectable but never inline-rendered.
 */
export const SAFE_IMAGE_PREVIEW_MIME_TYPES: ReadonlySet<string> = new Set([
  "image/png",
  "image/jpeg",
  "image/gif",
  "image/webp",
  "image/bmp",
  "image/x-icon",
  "image/avif",
  "image/tiff",
  "image/apng",
]);

/** Extracts the lowercase extension (without dot) from a file name or path. */
export function extensionOf(fileName: string): string {
  const base = fileName.trim().split(/[\\/]/).pop() ?? "";
  const lastDot = base.lastIndexOf(".");
  if (lastDot < 0 || lastDot === base.length - 1) {
    return "";
  }
  return base.slice(lastDot + 1).toLowerCase();
}

function lookupMimeByExtension(fileName: string): string | undefined {
  const ext = extensionOf(fileName).replace(/^\.+/, "");
  if (!ext) {
    return undefined;
  }
  return UPLOAD_MIME_BY_EXTENSION[ext];
}

/** Resolves the upload MIME type from a file name; unknown extensions use `fallback`. */
export function mimeForFileName(fileName: string, fallback?: string): string {
  const detected = lookupMimeByExtension(fileName);
  if (detected) {
    return detected;
  }
  const trimmedFallback = (fallback ?? "").trim();
  return trimmedFallback || DEFAULT_BINARY_MIME_TYPE;
}

/** Returns true when the file name has a known image extension. */
export function isImageFileName(fileName: string): boolean {
  const ext = extensionOf(fileName).replace(/^\.+/, "");
  return ext.length > 0 && Object.prototype.hasOwnProperty.call(IMAGE_MIME_BY_EXTENSION, ext);
}

/** Human-readable IEC byte size, e.g. `0 B`, `1536 -> "1.5 KiB"`, `16 MiB`. */
export function formatByteSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return "0 B";
  }
  if (bytes < 1024) {
    return `${Math.round(bytes)} B`;
  }
  const units = ["KiB", "MiB", "GiB", "TiB"];
  let value = bytes;
  let unitIndex = -1;
  while (value >= 1024 && unitIndex < units.length - 1) {
    value /= 1024;
    unitIndex += 1;
  }
  const formatted = value >= 10 ? value.toFixed(1) : value.toFixed(2);
  const trimmed = formatted.replace(/\.0+$/, "").replace(/(\.\d*[1-9])0+$/, "$1");
  return `${trimmed} ${units[unitIndex]}`;
}

/** Strips a `data:<mediatype>;base64,` prefix if present, otherwise returns input unchanged. */
export function stripDataUrlPrefix(raw: string): string {
  if (!/^data:/i.test(raw)) {
    return raw;
  }
  const comma = raw.indexOf(",");
  if (comma < 0) {
    return raw;
  }
  return raw.slice(comma + 1);
}

/** Estimates decoded byte length of base64 (or data URL) text without decoding it. */
export function estimateBase64Bytes(base64: string): number {
  const payload = stripDataUrlPrefix(base64).replace(/\s+/g, "");
  if (payload.length === 0) {
    return 0;
  }
  let padding = 0;
  if (payload.endsWith("==")) {
    padding = 2;
  } else if (payload.endsWith("=")) {
    padding = 1;
  }
  return Math.max(0, Math.floor((payload.length * 3) / 4) - padding);
}

/**
 * Reads a browser File as raw base64 (data URL prefix removed).
 * Rejects files larger than `MAX_UPLOAD_BYTES` (16 MiB) before reading.
 */
export function readFileAsBase64(file: File): Promise<string> {
  if (file.size > MAX_UPLOAD_BYTES) {
    return Promise.reject(
      new Error(
        `File "${file.name}" is ${formatByteSize(file.size)}; the maximum upload size is ${formatByteSize(MAX_UPLOAD_BYTES)} (16 MiB).`,
      ),
    );
  }
  if (typeof FileReader === "undefined") {
    return Promise.reject(new Error("FileReader is not available in this environment."));
  }
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => {
      reject(new Error(`Failed to read file "${file.name}".`));
    };
    reader.onload = () => {
      const result = reader.result;
      if (typeof result !== "string") {
        reject(new Error(`Failed to read file "${file.name}": unexpected FileReader result.`));
        return;
      }
      resolve(stripDataUrlPrefix(result));
    };
    reader.readAsDataURL(file);
  });
}
