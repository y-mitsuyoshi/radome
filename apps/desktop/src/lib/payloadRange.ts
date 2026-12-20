export const PAYLOAD_PAGE_SIZE = 200;

export interface LinePageRequest {
  pageIndex: number;
  startLine: number;
  count: number;
}

/**
 * Computes which fixed-size line pages cover the visible range [firstLine, lastLine].
 */
export function computeRequiredPages(
  firstLine: number,
  lastLine: number,
  totalLines: number,
  pageSize: number = PAYLOAD_PAGE_SIZE,
): LinePageRequest[] {
  if (totalLines <= 0 || lastLine < firstLine) {
    return [];
  }
  const clampedFirst = Math.max(0, Math.min(firstLine, totalLines - 1));
  const clampedLast = Math.max(clampedFirst, Math.min(lastLine, totalLines - 1));

  const startPage = Math.floor(clampedFirst / pageSize);
  const endPage = Math.floor(clampedLast / pageSize);

  const pages: LinePageRequest[] = [];
  for (let p = startPage; p <= endPage; p += 1) {
    const startLine = p * pageSize;
    const count = Math.min(pageSize, totalLines - startLine);
    pages.push({ pageIndex: p, startLine, count });
  }
  return pages;
}

export const MAX_CACHED_PAGES = 24;

/**
 * Selects which cached page indices to keep so the viewer page cache stays
 * bounded. Pages in `requiredPages` are never evicted; remaining slots are
 * filled with cached pages nearest to the required visible range (ties keep
 * lower page indices first). When no pages are required, the middle cached
 * page is used as the anchor.
 */
export function selectPagesToRetain(
  cachedPages: Iterable<number>,
  requiredPages: Iterable<number>,
  maxPages: number = MAX_CACHED_PAGES,
): Set<number> {
  const cached = Array.from(new Set(cachedPages)).sort((a, b) => a - b);
  if (cached.length === 0) {
    return new Set();
  }
  if (cached.length <= maxPages) {
    return new Set(cached);
  }

  const cachedSet = new Set(cached);
  const requiredList = Array.from(new Set(requiredPages)).filter((page) =>
    Number.isFinite(page),
  );
  const retain = new Set<number>();
  for (const page of requiredList) {
    if (cachedSet.has(page)) {
      retain.add(page);
    }
  }

  let rangeStart: number;
  let rangeEnd: number;
  if (requiredList.length > 0) {
    rangeStart = Math.min(...requiredList);
    rangeEnd = Math.max(...requiredList);
  } else {
    const middle = cached[Math.floor((cached.length - 1) / 2)] ?? 0;
    rangeStart = middle;
    rangeEnd = middle;
  }

  const candidates: Array<{ pageIndex: number; distance: number }> = [];
  for (const page of cached) {
    if (retain.has(page)) {
      continue;
    }
    const distance =
      page < rangeStart ? rangeStart - page : page > rangeEnd ? page - rangeEnd : 0;
    candidates.push({ pageIndex: page, distance });
  }
  candidates.sort((a, b) => a.distance - b.distance || a.pageIndex - b.pageIndex);

  for (const candidate of candidates) {
    if (retain.size >= maxPages) {
      break;
    }
    retain.add(candidate.pageIndex);
  }
  return retain;
}

export function splitPayloadLines(text: string): string[] {
  if (text.length === 0) {
    return [];
  }
  const trimmed = text.endsWith("\n") ? text.slice(0, -1) : text;
  return trimmed.split("\n");
}
