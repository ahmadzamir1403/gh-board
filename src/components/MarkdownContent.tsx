import { useEffect, useMemo, useState } from 'react';
import { createPortal } from 'react-dom';
import ReactMarkdown, { type Components } from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { ExternalLink, Image as ImageIcon, Loader2, X } from 'lucide-react';
import { isGithubHostedImageUrl, preprocessGithubMarkdown } from '../lib/markdown';
import { openExternalUrl, proxyGithubImage } from '../lib/tauri';

export interface MarkdownContentProps {
  content: string;
  className?: string;
}

const imageDataCache = new Map<string, string>();
const imageInFlight = new Map<string, Promise<string>>();

function fetchProxiedImage(url: string): Promise<string> {
  const cached = imageDataCache.get(url);
  if (cached) return Promise.resolve(cached);

  const pending = imageInFlight.get(url);
  if (pending) return pending;

  const request = proxyGithubImage(url)
    .then((dataUrl) => {
      imageDataCache.set(url, dataUrl);
      imageInFlight.delete(url);
      return dataUrl;
    })
    .catch((err) => {
      imageInFlight.delete(url);
      throw err;
    });

  imageInFlight.set(url, request);
  return request;
}

interface LightboxState {
  displaySrc: string;
  originalSrc: string;
  alt: string;
}

function ImageLightbox({
  lightbox,
  onClose,
}: {
  lightbox: LightboxState;
  onClose: () => void;
}) {
  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', handleKeyDown, true);
    return () => window.removeEventListener('keydown', handleKeyDown, true);
  }, [onClose]);

  const node = (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={lightbox.alt || 'Image preview'}
      className="fixed inset-0 z-[60] flex flex-col items-center justify-center bg-black/85 p-4"
      onClick={onClose}
    >
      <div
        className="mb-3 flex w-full max-w-[92vw] items-center justify-between gap-3"
        onClick={(e) => e.stopPropagation()}
      >
        <span className="min-w-0 truncate text-[13px] font-medium text-[var(--text-primary)]">
          {lightbox.alt || 'Image preview'}
        </span>
        <div className="flex shrink-0 items-center gap-2">
          <a
            href={lightbox.originalSrc}
            target="_blank"
            rel="noreferrer"
            onClick={(e) => {
              e.preventDefault();
              e.stopPropagation();
              void openExternalUrl(lightbox.originalSrc);
            }}
            className="inline-flex h-8 items-center gap-1.5 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface-elevated)] px-2.5 text-[13px] text-[var(--text-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-surface-hover)] ui-transition-colors"
          >
            <span>Open original</span>
            <ExternalLink className="h-3.5 w-3.5" />
          </a>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close image preview"
            className="flex h-8 w-8 items-center justify-center rounded-md border border-[var(--border-default)] bg-[var(--bg-surface-elevated)] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] ui-transition-colors"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>

      <img
        src={lightbox.displaySrc}
        alt={lightbox.alt}
        onClick={(e) => e.stopPropagation()}
        className="max-h-[84vh] max-w-[92vw] rounded-lg border border-[var(--border-default)] bg-[var(--bg-canvas)] object-contain shadow-2xl"
      />
    </div>
  );

  if (typeof document === 'undefined') return node;
  return createPortal(node, document.body);
}

function GitHubImage({
  src,
  alt,
  onOpenLightbox,
}: {
  src?: string;
  alt?: string;
  onOpenLightbox: (state: LightboxState) => void;
}) {
  const originalSrc = (src ?? '').trim();
  const shouldProactivelyProxy = useMemo(
    () => (originalSrc ? isGithubHostedImageUrl(originalSrc) : false),
    [originalSrc],
  );

  const [displaySrc, setDisplaySrc] = useState<string | null>(() => {
    if (!originalSrc) return null;
    const cached = imageDataCache.get(originalSrc);
    if (cached) return cached;
    return shouldProactivelyProxy ? null : originalSrc;
  });
  const [isLoading, setIsLoading] = useState<boolean>(
    () => Boolean(originalSrc && shouldProactivelyProxy && !imageDataCache.has(originalSrc)),
  );
  const [triedProxy, setTriedProxy] = useState<boolean>(
    () => Boolean(originalSrc && (shouldProactivelyProxy || imageDataCache.has(originalSrc))),
  );
  const [hasError, setHasError] = useState<boolean>(false);

  useEffect(() => {
    if (!originalSrc) {
      setDisplaySrc(null);
      setIsLoading(false);
      setHasError(true);
      return;
    }

    const cached = imageDataCache.get(originalSrc);
    if (cached) {
      setDisplaySrc(cached);
      setIsLoading(false);
      setTriedProxy(true);
      setHasError(false);
      return;
    }

    if (!shouldProactivelyProxy) {
      setDisplaySrc(originalSrc);
      setIsLoading(false);
      setTriedProxy(false);
      setHasError(false);
      return;
    }

    let cancelled = false;
    setIsLoading(true);
    setTriedProxy(true);
    setHasError(false);

    void fetchProxiedImage(originalSrc)
      .then((dataUrl) => {
        if (cancelled) return;
        setDisplaySrc(dataUrl);
        setIsLoading(false);
      })
      .catch(() => {
        if (cancelled) return;
        // Fall back to direct URL if proxy fails (e.g. public asset or browser preview)
        setDisplaySrc(originalSrc);
        setIsLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [originalSrc, shouldProactivelyProxy]);

  if (!originalSrc) return null;

  const handleImgError = () => {
    if (!triedProxy && /^https?:\/\//i.test(originalSrc)) {
      setTriedProxy(true);
      setIsLoading(true);
      void fetchProxiedImage(originalSrc)
        .then((dataUrl) => {
          setDisplaySrc(dataUrl);
          setIsLoading(false);
          setHasError(false);
        })
        .catch(() => {
          setIsLoading(false);
          setHasError(true);
        });
      return;
    }
    setIsLoading(false);
    setHasError(true);
  };

  if (isLoading) {
    return (
      <span className="my-2 inline-flex items-center gap-2 rounded-md border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-2 text-[13px] text-[var(--text-muted)]">
        <Loader2 className="h-3.5 w-3.5 animate-spin text-[var(--accent-hover)]" />
        <span>Loading image...</span>
      </span>
    );
  }

  if (hasError || !displaySrc) {
    return (
      <a
        href={originalSrc}
        target="_blank"
        rel="noreferrer"
        onClick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          void openExternalUrl(originalSrc);
        }}
        className="my-2 inline-flex items-center gap-2 rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-3 py-2 text-[13px] text-[var(--text-secondary)] no-underline hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] ui-transition-colors"
      >
        <ImageIcon className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
        <span className="truncate">{alt || 'Open image on GitHub'}</span>
        <ExternalLink className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
      </a>
    );
  }

  return (
    <span className="my-2 block">
      <img
        src={displaySrc}
        alt={alt ?? ''}
        loading="lazy"
        onError={handleImgError}
        onClick={() =>
          onOpenLightbox({
            displaySrc,
            originalSrc,
            alt: alt ?? '',
          })
        }
        className="max-h-[380px] max-w-full cursor-zoom-in rounded-md border border-[var(--border-subtle)] bg-[var(--bg-canvas)] object-contain"
      />
    </span>
  );
}

export function MarkdownContent({ content, className }: MarkdownContentProps) {
  const [lightbox, setLightbox] = useState<LightboxState | null>(null);

  const processed = useMemo(() => preprocessGithubMarkdown(content), [content]);

  const components = useMemo<Components>(
    () => ({
      img: ({ src, alt }) => (
        <GitHubImage
          src={src}
          alt={alt}
          onOpenLightbox={(state) => setLightbox(state)}
        />
      ),
      a: ({ href, children, ...rest }) => (
        <a href={href} target="_blank" rel="noreferrer" {...rest}>
          {children}
        </a>
      ),
    }),
    [],
  );

  return (
    <>
      <div className={className ? `gh-markdown ${className}` : 'gh-markdown'}>
        <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
          {processed}
        </ReactMarkdown>
      </div>
      {lightbox && (
        <ImageLightbox lightbox={lightbox} onClose={() => setLightbox(null)} />
      )}
    </>
  );
}
