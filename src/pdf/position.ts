interface Position {
  page: number;
  offset: number;
}

/** A page-relative offset survives fit-to-width changes and mixed page sizes. */
export function trackPosition(
  viewport: HTMLElement,
  src: string,
  setPage: (page: number) => void,
  post: (message: unknown) => void,
) {
  const pages = viewport.querySelectorAll<HTMLElement>("[data-page]");
  let moved = false;
  let lastTop = viewport.scrollTop;
  let pending: Position | undefined;
  let timer: number | undefined;

  // Find the first page crossing the viewport edge, skipping any gap above it.
  function pageAt(y: number) {
    let low = 0;
    let high = pages.length - 1;
    while (low < high) {
      const mid = Math.floor((low + high) / 2);
      if (pages[mid].getBoundingClientRect().bottom <= y) low = mid + 1;
      else high = mid;
    }
    return low;
  }

  function flush() {
    window.clearTimeout(timer);
    if (pending) post({ mirage: "pdf-position", position: pending });
    pending = undefined;
  }

  function scroll() {
    if (!pages.length || lastTop === viewport.scrollTop || !viewport.clientHeight) return;
    moved = true;
    lastTop = viewport.scrollTop;
    const top = viewport.getBoundingClientRect().top;
    const index = pageAt(top);
    const rect = pages[index].getBoundingClientRect();
    if (!rect.height) return;
    setPage(pageAt(top + viewport.clientHeight / 3) + 1);
    pending = { page: index + 1, offset: Math.max(0, (top - rect.top) / rect.height) };
    window.clearTimeout(timer);
    timer = window.setTimeout(flush, 200);
  }

  function resume(position: Position) {
    // Never jump under the reader if the worker replied after they started scrolling.
    if (moved || !pages.length || viewport.scrollTop !== lastTop) return;
    if (!Number.isInteger(position?.page) || position.page < 1 || position.page > pages.length) return;
    if (!Number.isFinite(position.offset) || position.offset < 0 || position.offset > 1) return;
    const rect = pages[position.page - 1].getBoundingClientRect();
    const top = viewport.getBoundingClientRect().top;
    viewport.scrollTop = position.page === 1 && position.offset === 0
      ? 0
      : viewport.scrollTop + rect.top - top + rect.height * position.offset;
    lastTop = viewport.scrollTop;
    setPage(position.page);
  }

  viewport.addEventListener("scroll", scroll);
  viewport.addEventListener("scrollend", flush);
  window.addEventListener("pagehide", flush);
  const explicitPage = Number(new URLSearchParams(src.split("#")[1]).get("page"));
  if (Number.isInteger(explicitPage) && explicitPage > 0 && explicitPage <= pages.length) {
    resume({ page: explicitPage, offset: 0 });
  } else {
    post({ mirage: "pdf-resume" });
  }
  return {
    resume,
    dispose() {
      flush();
      viewport.removeEventListener("scroll", scroll);
      viewport.removeEventListener("scrollend", flush);
      window.removeEventListener("pagehide", flush);
    },
  };
}
