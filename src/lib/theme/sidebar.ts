const STORAGE_KEY = "ircx.sidebar.compact";

export function storedSidebarCompact(): boolean {
  try {
    return localStorage.getItem(STORAGE_KEY) === "true";
  } catch {
    return false;
  }
}

export function storeSidebarCompact(compact: boolean): void {
  try {
    localStorage.setItem(STORAGE_KEY, String(compact));
  } catch {
    // The setting still applies for this session when storage is unavailable.
  }
}

const PREVIEWS_KEY = "ircx.sidebar.previews";

/** On unless the reader turned it off: absent is the default, not "off". */
export function storedSidebarPreviews(): boolean {
  try {
    return localStorage.getItem(PREVIEWS_KEY) !== "false";
  } catch {
    return true;
  }
}

export function storeSidebarPreviews(previews: boolean): void {
  try {
    localStorage.setItem(PREVIEWS_KEY, String(previews));
  } catch {
    // The setting still applies for this session when storage is unavailable.
  }
}
