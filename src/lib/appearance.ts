export type ThemeId = 'obsidian' | 'cyberpunk' | 'nature';

export type BackgroundPreset = 'none' | 'cyberpunk' | 'nature' | 'custom';

export interface AppearanceSettings {
  theme: ThemeId;
  backgroundPreset: BackgroundPreset;
  backgroundDim: number;
  backgroundBlur: number;
  customBackgroundName: string | null;
}

export const APPEARANCE_STORAGE_KEY = 'gh-board:appearance:v1';

export const DEFAULT_APPEARANCE: AppearanceSettings = {
  theme: 'obsidian',
  backgroundPreset: 'none',
  backgroundDim: 62,
  backgroundBlur: 4,
  customBackgroundName: null,
};

const VALID_THEMES = new Set<ThemeId>(['obsidian', 'cyberpunk', 'nature']);
const VALID_PRESETS = new Set<BackgroundPreset>(['none', 'cyberpunk', 'nature', 'custom']);
const ALLOWED_MIME_TYPES = new Set([
  'image/png',
  'image/jpeg',
  'image/webp',
  'image/gif',
]);
const MAX_IMAGE_BYTES = 25 * 1024 * 1024; // 25 MB

const MEDIA_DB_NAME = 'gh-board-media';
const MEDIA_DB_VERSION = 1;
const MEDIA_STORE_NAME = 'backgrounds';
const CUSTOM_BG_KEY = 'custom-bg';

export function clampAppearance(
  input: Partial<AppearanceSettings>,
  base: AppearanceSettings = DEFAULT_APPEARANCE,
): AppearanceSettings {
  const theme =
    input.theme && VALID_THEMES.has(input.theme) ? input.theme : base.theme;
  const backgroundPreset =
    input.backgroundPreset && VALID_PRESETS.has(input.backgroundPreset)
      ? input.backgroundPreset
      : base.backgroundPreset;
  const rawDim =
    typeof input.backgroundDim === 'number' && Number.isFinite(input.backgroundDim)
      ? input.backgroundDim
      : base.backgroundDim;
  const rawBlur =
    typeof input.backgroundBlur === 'number' && Number.isFinite(input.backgroundBlur)
      ? input.backgroundBlur
      : base.backgroundBlur;

  return {
    theme,
    backgroundPreset,
    backgroundDim: Math.min(90, Math.max(30, Math.round(rawDim))),
    backgroundBlur: Math.min(20, Math.max(0, Math.round(rawBlur))),
    customBackgroundName:
      input.customBackgroundName !== undefined
        ? input.customBackgroundName
        : base.customBackgroundName,
  };
}

export function loadAppearanceSettings(): AppearanceSettings {
  if (typeof window === 'undefined') return { ...DEFAULT_APPEARANCE };
  try {
    const raw = window.localStorage.getItem(APPEARANCE_STORAGE_KEY);
    if (!raw) return { ...DEFAULT_APPEARANCE };
    const parsed = JSON.parse(raw) as Partial<AppearanceSettings>;
    return clampAppearance(parsed, DEFAULT_APPEARANCE);
  } catch {
    return { ...DEFAULT_APPEARANCE };
  }
}

export function saveAppearanceSettings(settings: AppearanceSettings): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(APPEARANCE_STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // Ignore storage quota or private-mode failures
  }
}

function openMediaDb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    if (typeof window === 'undefined' || !('indexedDB' in window)) {
      reject(new Error('IndexedDB is unavailable in this environment.'));
      return;
    }
    const request = window.indexedDB.open(MEDIA_DB_NAME, MEDIA_DB_VERSION);
    request.onupgradeneeded = () => {
      const db = request.result;
      if (!db.objectStoreNames.contains(MEDIA_STORE_NAME)) {
        db.createObjectStore(MEDIA_STORE_NAME);
      }
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () =>
      reject(request.error ?? new Error('Unable to open background media database.'));
  });
}

export async function saveCustomBackgroundBlob(file: File): Promise<string> {
  const mime = file.type.toLowerCase();
  const hasAllowedExtension = /\.(png|jpe?g|webp|gif)$/i.test(file.name);
  if (!ALLOWED_MIME_TYPES.has(mime) && !(mime === '' && hasAllowedExtension)) {
    throw new Error('Please choose a PNG, JPG, WebP, or GIF image.');
  }
  if (file.size <= 0) {
    throw new Error('Selected image file is empty.');
  }
  if (file.size > MAX_IMAGE_BYTES) {
    throw new Error('Image must be 25 MB or smaller.');
  }

  const db = await openMediaDb();
  try {
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(MEDIA_STORE_NAME, 'readwrite');
      const store = tx.objectStore(MEDIA_STORE_NAME);
      store.put(file, CUSTOM_BG_KEY);
      tx.oncomplete = () => resolve();
      tx.onerror = () =>
        reject(tx.error ?? new Error('Unable to save background image locally.'));
      tx.onabort = () =>
        reject(tx.error ?? new Error('Background image save was aborted.'));
    });
  } finally {
    db.close();
  }

  return URL.createObjectURL(file);
}

export async function loadCustomBackgroundUrl(): Promise<string | null> {
  if (typeof window === 'undefined' || !('indexedDB' in window)) return null;
  let db: IDBDatabase;
  try {
    db = await openMediaDb();
  } catch {
    return null;
  }

  try {
    const blob = await new Promise<Blob | null>((resolve, reject) => {
      const tx = db.transaction(MEDIA_STORE_NAME, 'readonly');
      const store = tx.objectStore(MEDIA_STORE_NAME);
      const req = store.get(CUSTOM_BG_KEY);
      req.onsuccess = () => {
        const result = req.result;
        resolve(result instanceof Blob ? result : null);
      };
      req.onerror = () =>
        reject(req.error ?? new Error('Unable to load background image.'));
    });
    return blob ? URL.createObjectURL(blob) : null;
  } catch {
    return null;
  } finally {
    db.close();
  }
}

export async function clearCustomBackgroundBlob(): Promise<void> {
  if (typeof window === 'undefined' || !('indexedDB' in window)) return;
  let db: IDBDatabase;
  try {
    db = await openMediaDb();
  } catch {
    return;
  }

  try {
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(MEDIA_STORE_NAME, 'readwrite');
      const store = tx.objectStore(MEDIA_STORE_NAME);
      store.delete(CUSTOM_BG_KEY);
      tx.oncomplete = () => resolve();
      tx.onerror = () =>
        reject(tx.error ?? new Error('Unable to remove background image.'));
    });
  } finally {
    db.close();
  }
}

export function resolveBackgroundUrl(
  preset: BackgroundPreset,
  customUrl: string | null,
): string | null {
  if (preset === 'cyberpunk') return '/backgrounds/cyberpunk.png';
  if (preset === 'nature') return '/backgrounds/nature.png';
  if (preset === 'custom') return customUrl;
  return null;
}
