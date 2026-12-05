export interface PreparedImageUpload {
  filename: string;
  dataBase64: string;
  mime: string;
}

const ALLOWED_IMAGE_MIME_TYPES = new Set([
  'image/png',
  'image/jpeg',
  'image/webp',
  'image/gif',
]);

const EXT_TO_MIME: Record<string, string> = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  webp: 'image/webp',
  gif: 'image/gif',
};

const MIME_TO_EXT: Record<string, string> = {
  'image/png': 'png',
  'image/jpeg': 'jpg',
  'image/webp': 'webp',
  'image/gif': 'gif',
};

const MAX_UPLOAD_IMAGE_BYTES = 10 * 1024 * 1024; // 10 MB

const GITHUB_S3_USER_ASSET_HOST_RE =
  /^github-production-user-asset-[a-z0-9-]+\.s3\.amazonaws\.com$/i;

function extractHtmlAttribute(tag: string, attrName: string): string | null {
  const re = new RegExp(
    `(?:^|[\\s<])${attrName}\\s*=\\s*(?:"([^"]*)"|'([^']*)'|([^\\s"'=<>` + '`' + `]+))`,
    'i',
  );
  const match = re.exec(tag);
  if (!match) return null;
  return (match[1] ?? match[2] ?? match[3] ?? '').trim();
}

function isSafeHttpUrl(url: string): boolean {
  const trimmed = url.trim();
  if (!trimmed) return false;
  if (!/^https?:\/\//i.test(trimmed)) return false;
  for (let i = 0; i < trimmed.length; i += 1) {
    const code = trimmed.charCodeAt(i);
    if (code <= 0x20 || code === 0x7f) return false;
  }
  return true;
}

function buildMarkdownImageFromTag(imgTag: string): string | null {
  const rawSrc = extractHtmlAttribute(imgTag, 'src');
  if (!rawSrc || !isSafeHttpUrl(rawSrc)) {
    return null;
  }
  const rawAlt = extractHtmlAttribute(imgTag, 'alt') ?? 'image';
  const safeAlt = rawAlt
    .replace(/[\r\n]+/g, ' ')
    .replace(/\]/g, '\\]')
    .trim();
  const safeSrc = rawSrc.replace(/\(/g, '%28').replace(/\)/g, '%29');
  return `![${safeAlt}](${safeSrc})`;
}

function transformHtmlImagesInSegment(segment: string): string {
  // First collapse <picture>...</picture> blocks that wrap a valid http(s) <img>
  const withoutPictures = segment.replace(
    /<picture\b[^>]*>([\s\S]*?)<\/picture>/gi,
    (fullMatch, inner: string) => {
      const imgMatch = /<img\b[\s\S]*?\/?>/i.exec(inner);
      if (!imgMatch) return fullMatch;
      const md = buildMarkdownImageFromTag(imgMatch[0]);
      return md ? `\n\n${md}\n\n` : fullMatch;
    },
  );

  // Convert standalone <img ...> tags (including multi-line tags)
  return withoutPictures.replace(/<img\b[\s\S]*?\/?>/gi, (imgTag) => {
    const md = buildMarkdownImageFromTag(imgTag);
    return md ?? imgTag;
  });
}

function transformOutsideInlineCode(text: string): string {
  let out = '';
  let cursor = 0;

  while (cursor < text.length) {
    const tickStart = text.indexOf('`', cursor);
    if (tickStart === -1) {
      out += transformHtmlImagesInSegment(text.slice(cursor));
      break;
    }

    if (tickStart > cursor) {
      out += transformHtmlImagesInSegment(text.slice(cursor, tickStart));
    }

    // Count opening backticks (CommonMark inline code spans match exact run length)
    let tickEnd = tickStart;
    while (tickEnd < text.length && text[tickEnd] === '`') {
      tickEnd += 1;
    }
    const ticks = text.slice(tickStart, tickEnd);
    const closeIdx = text.indexOf(ticks, tickEnd);
    if (closeIdx === -1) {
      out += transformHtmlImagesInSegment(text.slice(tickStart));
      break;
    }

    out += text.slice(tickStart, closeIdx + ticks.length);
    cursor = closeIdx + ticks.length;
  }

  return out;
}

/**
 * Converts GitHub raw HTML `<img>` and `<picture>` tags into safe Markdown `![alt](src)`
 * only for `http://` and `https://` URLs, while preserving fenced and inline code blocks.
 */
export function preprocessGithubMarkdown(markdown: string): string {
  if (!markdown) return '';

  const lines = markdown.split(/\r?\n/);
  const resultParts: string[] = [];
  let plainBuffer: string[] = [];
  let activeFenceChar: '`' | '~' | null = null;
  let activeFenceLen = 0;

  const flushPlain = () => {
    if (plainBuffer.length === 0) return;
    resultParts.push(transformOutsideInlineCode(plainBuffer.join('\n')));
    plainBuffer = [];
  };

  for (const line of lines) {
    const trimmedStart = line.trimStart();
    if (activeFenceChar === null) {
      const openMatch = /^(`{3,}|~{3,})/.exec(trimmedStart);
      if (openMatch) {
        flushPlain();
        activeFenceChar = openMatch[1][0] as '`' | '~';
        activeFenceLen = openMatch[1].length;
        resultParts.push(line);
        continue;
      }
      plainBuffer.push(line);
    } else {
      resultParts.push(line);
      const closeRe = new RegExp(`^${activeFenceChar}{${activeFenceLen},}\\s*$`);
      if (closeRe.test(trimmedStart)) {
        activeFenceChar = null;
        activeFenceLen = 0;
      }
    }
  }

  flushPlain();
  return resultParts.join('\n');
}

export function isGithubHostedImageUrl(url: string): boolean {
  if (!url) return false;
  let parsed: URL;
  try {
    parsed = new URL(url.trim());
  } catch {
    return false;
  }

  if (parsed.protocol !== 'https:') return false;
  const host = parsed.hostname.toLowerCase();

  if (host === 'github.com') {
    const path = parsed.pathname.toLowerCase();
    return (
      path.startsWith('/user-attachments/') ||
      path.includes('/blob/') ||
      path.includes('/raw/') ||
      path.includes('/assets/')
    );
  }

  if (
    host === 'raw.githubusercontent.com' ||
    host === 'user-images.githubusercontent.com' ||
    host === 'private-user-images.githubusercontent.com' ||
    host === 'avatars.githubusercontent.com' ||
    host === 'objects.githubusercontent.com' ||
    host.endsWith('.githubusercontent.com') ||
    host.endsWith('.githubassets.com') ||
    GITHUB_S3_USER_ASSET_HOST_RE.test(host)
  ) {
    return true;
  }

  return false;
}

export async function fileToImageUpload(file: File): Promise<PreparedImageUpload> {
  const extMatch = /\.([a-z0-9]+)$/i.exec(file.name);
  const ext = extMatch ? extMatch[1].toLowerCase() : '';
  const rawMime = file.type.toLowerCase();
  const mime = ALLOWED_IMAGE_MIME_TYPES.has(rawMime)
    ? rawMime
    : ext && EXT_TO_MIME[ext]
      ? EXT_TO_MIME[ext]
      : '';

  if (!mime) {
    throw new Error('Please choose a PNG, JPG, WebP, or GIF image.');
  }
  if (file.size <= 0) {
    throw new Error('Selected image file is empty.');
  }
  if (file.size > MAX_UPLOAD_IMAGE_BYTES) {
    throw new Error('Image must be 10 MB or smaller.');
  }

  const dataUrl = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === 'string') {
        resolve(reader.result);
      } else {
        reject(new Error('Unable to read image file.'));
      }
    };
    reader.onerror = () =>
      reject(reader.error ?? new Error('Unable to read image file.'));
    reader.readAsDataURL(file);
  });

  const base64Marker = 'base64,';
  const markerIdx = dataUrl.indexOf(base64Marker);
  if (markerIdx === -1) {
    throw new Error('Unable to encode image as base64.');
  }
  const dataBase64 = dataUrl.slice(markerIdx + base64Marker.length).trim();

  const fallbackExt = MIME_TO_EXT[mime] ?? 'png';
  const filename =
    file.name && file.name.trim().length > 0
      ? file.name.trim()
      : `pasted-image.${fallbackExt}`;

  return { filename, dataBase64, mime };
}
