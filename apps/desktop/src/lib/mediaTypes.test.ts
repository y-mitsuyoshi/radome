// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  DEFAULT_BINARY_MIME_TYPE,
  IMAGE_MIME_BY_EXTENSION,
  MAX_UPLOAD_BYTES,
  SAFE_IMAGE_PREVIEW_MIME_TYPES,
  UPLOAD_MIME_BY_EXTENSION,
  estimateBase64Bytes,
  extensionOf,
  formatByteSize,
  isImageFileName,
  mimeForFileName,
  readFileAsBase64,
  stripDataUrlPrefix,
} from "./mediaTypes";

const IMAGE_CASES: Array<[string, string]> = [
  ["png", "image/png"],
  ["jpg", "image/jpeg"],
  ["jpeg", "image/jpeg"],
  ["gif", "image/gif"],
  ["webp", "image/webp"],
  ["svg", "image/svg+xml"],
  ["bmp", "image/bmp"],
  ["ico", "image/x-icon"],
  ["avif", "image/avif"],
  ["tiff", "image/tiff"],
  ["tif", "image/tiff"],
  ["apng", "image/apng"],
];

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("image and upload MIME tables", () => {
  it("maps the 12 image extensions identically to the backend table", () => {
    expect(Object.keys(IMAGE_MIME_BY_EXTENSION)).toHaveLength(12);
    for (const [ext, mime] of IMAGE_CASES) {
      expect(IMAGE_MIME_BY_EXTENSION[ext]).toBe(mime);
      expect(UPLOAD_MIME_BY_EXTENSION[ext]).toBe(mime);
    }
    expect(UPLOAD_MIME_BY_EXTENSION.jpg).toBe("image/jpeg");
    expect(UPLOAD_MIME_BY_EXTENSION.jpeg).toBe("image/jpeg");
    expect(UPLOAD_MIME_BY_EXTENSION.tif).toBe("image/tiff");
  });

  it("maps common document/archive upload extensions", () => {
    const expected: Array<[string, string]> = [
      ["json", "application/json"],
      ["xml", "application/xml"],
      ["txt", "text/plain"],
      ["csv", "text/csv"],
      ["pdf", "application/pdf"],
      ["zip", "application/zip"],
      ["yaml", "application/yaml"],
      ["yml", "application/yaml"],
    ];
    for (const [ext, mime] of expected) {
      expect(UPLOAD_MIME_BY_EXTENSION[ext]).toBe(mime);
    }
  });

  it("resolves MIME types case-insensitively, with paths, leading dots, and fallbacks", () => {
    for (const [ext, mime] of IMAGE_CASES) {
      expect(mimeForFileName(`photo.${ext.toUpperCase()}`)).toBe(mime);
      expect(mimeForFileName(`dir/sub/Photo.${ext}`)).toBe(mime);
      expect(mimeForFileName(`C:\\uploads\\Photo.${ext}`)).toBe(mime);
      expect(mimeForFileName(`.${ext}`)).toBe(mime);
    }
    expect(mimeForFileName("notes.txt")).toBe("text/plain");
    expect(mimeForFileName("data.YAML")).toBe("application/yaml");
    expect(mimeForFileName("archive.unknown")).toBe(DEFAULT_BINARY_MIME_TYPE);
    expect(mimeForFileName("no-extension")).toBe("application/octet-stream");
    expect(mimeForFileName("")).toBe("application/octet-stream");
    expect(mimeForFileName("archive.unknown", "application/vnd.custom")).toBe(
      "application/vnd.custom",
    );
    expect(mimeForFileName("archive.unknown", "   ")).toBe("application/octet-stream");
    // Known extensions win over an explicit fallback.
    expect(mimeForFileName("photo.png", "application/octet-stream")).toBe("image/png");
  });

  it("excludes SVG from the safe inline preview allowlist", () => {
    expect(SAFE_IMAGE_PREVIEW_MIME_TYPES.has("image/svg+xml")).toBe(false);
    for (const mime of [
      "image/png",
      "image/jpeg",
      "image/gif",
      "image/webp",
      "image/bmp",
      "image/x-icon",
      "image/avif",
      "image/tiff",
      "image/apng",
    ]) {
      expect(SAFE_IMAGE_PREVIEW_MIME_TYPES.has(mime)).toBe(true);
    }
    expect(SAFE_IMAGE_PREVIEW_MIME_TYPES.size).toBe(9);
    for (const [ext, mime] of IMAGE_CASES) {
      if (ext === "svg") {
        continue;
      }
      expect(SAFE_IMAGE_PREVIEW_MIME_TYPES.has(mime)).toBe(true);
    }
  });

  it("detects image file names and extracts extensions", () => {
    expect(isImageFileName("photo.png")).toBe(true);
    expect(isImageFileName("PHOTO.JPEG")).toBe(true);
    expect(isImageFileName("icon.svg")).toBe(true);
    expect(isImageFileName("dir/image.apng")).toBe(true);
    expect(isImageFileName("doc.pdf")).toBe(false);
    expect(isImageFileName("noext")).toBe(false);
    expect(isImageFileName("")).toBe(false);

    expect(extensionOf("photo.PNG")).toBe("png");
    expect(extensionOf("a/b/c.jpeg")).toBe("jpeg");
    expect(extensionOf("C:\\dir\\file.JPG")).toBe("jpg");
    expect(extensionOf(".png")).toBe("png");
    expect(extensionOf("archive.tar.gz")).toBe("gz");
    expect(extensionOf("noext")).toBe("");
    expect(extensionOf("trailing.")).toBe("");
    expect(extensionOf("   ")).toBe("");
  });
});

describe("byte size and base64 helpers", () => {
  it("caps uploads at 16 MiB", () => {
    expect(MAX_UPLOAD_BYTES).toBe(16 * 1024 * 1024);
  });

  it("formats byte sizes with IEC units", () => {
    expect(formatByteSize(0)).toBe("0 B");
    expect(formatByteSize(-10)).toBe("0 B");
    expect(formatByteSize(Number.NaN)).toBe("0 B");
    expect(formatByteSize(512)).toBe("512 B");
    expect(formatByteSize(1023)).toBe("1023 B");
    expect(formatByteSize(1024)).toBe("1 KiB");
    expect(formatByteSize(1536)).toBe("1.5 KiB");
    expect(formatByteSize(120_000)).toBe("117.2 KiB");
    expect(formatByteSize(1024 * 1024)).toBe("1 MiB");
    expect(formatByteSize(MAX_UPLOAD_BYTES)).toBe("16 MiB");
    expect(formatByteSize(1024 * 1024 * 1024)).toBe("1 GiB");
  });

  it("strips data URL prefixes and estimates decoded base64 bytes", () => {
    expect(stripDataUrlPrefix("data:text/plain;base64,aGVsbG8=")).toBe("aGVsbG8=");
    expect(stripDataUrlPrefix("data:image/png;base64,AP8Q")).toBe("AP8Q");
    expect(stripDataUrlPrefix("data:,")).toBe("");
    expect(stripDataUrlPrefix("aGVsbG8=")).toBe("aGVsbG8=");
    expect(stripDataUrlPrefix("plain,text,value")).toBe("plain,text,value");
    expect(stripDataUrlPrefix("data:not-a-data-url")).toBe("data:not-a-data-url");

    expect(estimateBase64Bytes("")).toBe(0);
    expect(estimateBase64Bytes("aGVsbG8=")).toBe(5);
    expect(estimateBase64Bytes("aGVsbG8")).toBe(5);
    expect(estimateBase64Bytes("YQ==")).toBe(1);
    expect(estimateBase64Bytes("YWI=")).toBe(2);
    expect(estimateBase64Bytes("YWJj")).toBe(3);
    expect(estimateBase64Bytes("AP8Q")).toBe(3);
    expect(estimateBase64Bytes("data:text/plain;base64,aGVsbG8=")).toBe(5);
    expect(estimateBase64Bytes("aGVs\nbG8=")).toBe(5);
    expect(estimateBase64Bytes("   ")).toBe(0);
  });
});

describe("readFileAsBase64", () => {
  it("reads a small File as raw base64 without the data URL prefix", async () => {
    const textFile = new File(["hello"], "note.txt", { type: "text/plain" });
    await expect(readFileAsBase64(textFile)).resolves.toBe("aGVsbG8=");

    const binaryFile = new File([new Uint8Array([0x00, 0xff, 0x10])], "blob.bin", {
      type: "application/octet-stream",
    });
    await expect(readFileAsBase64(binaryFile)).resolves.toBe("AP8Q");
  });

  it("rejects files larger than the 16 MiB upload cap before reading", async () => {
    const oversized = { name: "huge.bin", size: MAX_UPLOAD_BYTES + 1 } as unknown as File;
    await expect(readFileAsBase64(oversized)).rejects.toThrow(
      /huge\.bin.*maximum upload size is 16 MiB/,
    );
  });

  it("reports FileReader errors and unexpected results", async () => {
    class FailingFileReader {
      onerror: (() => void) | null = null;
      onload: (() => void) | null = null;
      result: unknown = null;
      readAsDataURL(): void {
        queueMicrotask(() => this.onerror?.());
      }
    }
    vi.stubGlobal("FileReader", FailingFileReader);
    await expect(readFileAsBase64(new File(["x"], "broken.txt"))).rejects.toThrow(
      'Failed to read file "broken.txt".',
    );

    class WeirdFileReader {
      onerror: (() => void) | null = null;
      onload: (() => void) | null = null;
      result: unknown = 42;
      readAsDataURL(): void {
        queueMicrotask(() => this.onload?.());
      }
    }
    vi.stubGlobal("FileReader", WeirdFileReader);
    await expect(readFileAsBase64(new File(["x"], "weird.txt"))).rejects.toThrow(
      "unexpected FileReader result",
    );
  });
});
