import type { DetectedAccount } from "./protocol";

const X_RESERVED = new Set([
  "home",
  "explore",
  "notifications",
  "messages",
  "i",
  "search",
  "settings",
  "compose",
  "hashtag",
  "login",
  "logout",
  "signup",
  "tos",
  "privacy",
]);

const IG_RESERVED = new Set([
  "p",
  "reel",
  "reels",
  "tv",
  "explore",
  "accounts",
  "direct",
  "stories",
  "developer",
  "about",
  "legal",
  "tags",
]);

function safeUrl(raw: string): URL | null {
  try {
    return new URL(raw);
  } catch {
    return null;
  }
}

function cleanHandle(raw: string): string {
  return raw.trim().replace(/^@+/, "");
}

/**
 * Pure URL-based account detector (safe to run inside service worker when content script is unavailable).
 */
export function detectAccountFromUrl(rawUrl: string): DetectedAccount | null {
  const u = safeUrl(rawUrl);
  if (!u || !/^https?:$/i.test(u.protocol)) return null;
  const host = u.hostname.toLowerCase().replace(/^www\.|^m\./, "");
  const segs = u.pathname.split("/").filter(Boolean);

  // X / Twitter
  if (host === "x.com" || host === "twitter.com") {
    if (segs.length >= 1) {
      const first = segs[0];
      if (!X_RESERVED.has(first.toLowerCase()) && /^[A-Za-z0-9_]{1,20}$/.test(first)) {
        return {
          site: "X",
          handle: `@${first}`,
          displayName: `@${first}`,
          url: `https://x.com/${first}`,
          source: "url",
        };
      }
    }
    return null;
  }

  // Instagram
  if (host === "instagram.com") {
    if (segs.length >= 2 && segs[0].toLowerCase() === "stories" && segs[1].toLowerCase() !== "highlights") {
      const h = segs[1];
      return {
        site: "Instagram",
        handle: `@${h}`,
        displayName: `@${h}`,
        url: `https://www.instagram.com/${h}/`,
        source: "url",
      };
    }
    if (segs.length >= 1 && !IG_RESERVED.has(segs[0].toLowerCase())) {
      const h = segs[0];
      if (/^[A-Za-z0-9._]{1,40}$/.test(h)) {
        return {
          site: "Instagram",
          handle: `@${h}`,
          displayName: `@${h}`,
          url: `https://www.instagram.com/${h}/`,
          source: "url",
        };
      }
    }
    return null;
  }

  // Pixiv user page
  if (host === "pixiv.net") {
    const usersIdx = segs.findIndex((s) => s.toLowerCase() === "users");
    if (usersIdx >= 0 && /^\d+$/.test(segs[usersIdx + 1] || "")) {
      const id = segs[usersIdx + 1];
      return {
        site: "Pixiv",
        handle: `users/${id}`,
        displayName: `Pixiv #${id}`,
        url: `https://www.pixiv.net/users/${id}`,
        source: "url",
      };
    }
    return null;
  }

  // YouTube channel URL
  if (host === "youtube.com") {
    if (segs.length >= 1 && segs[0].startsWith("@")) {
      const handle = segs[0];
      return {
        site: "YouTube",
        handle,
        displayName: handle,
        url: `https://www.youtube.com/${handle}`,
        source: "url",
      };
    }
    if (segs.length >= 2 && ["channel", "c", "user"].includes(segs[0].toLowerCase())) {
      return {
        site: "YouTube",
        handle: segs[1],
        displayName: segs[1],
        url: `https://www.youtube.com/${segs[0]}/${segs[1]}`,
        source: "url",
      };
    }
    return null;
  }

  // TikTok
  if (host === "tiktok.com") {
    if (segs.length >= 1 && segs[0].startsWith("@")) {
      const handle = segs[0];
      return {
        site: "TikTok",
        handle,
        displayName: handle,
        url: `https://www.tiktok.com/${handle}`,
        source: "url",
      };
    }
    return null;
  }

  // Reddit
  if (host === "reddit.com" || host === "old.reddit.com") {
    if (segs.length >= 2 && (segs[0].toLowerCase() === "user" || segs[0].toLowerCase() === "u")) {
      const name = segs[1];
      return {
        site: "Reddit",
        handle: `u/${name}`,
        displayName: `u/${name}`,
        url: `https://www.reddit.com/user/${name}/`,
        source: "url",
      };
    }
    if (segs.length >= 2 && segs[0].toLowerCase() === "r") {
      const sub = segs[1];
      return {
        site: "Reddit",
        handle: `r/${sub}`,
        displayName: `r/${sub}`,
        url: `https://www.reddit.com/r/${sub}/`,
        source: "url",
      };
    }
    return null;
  }

  return null;
}

/**
 * Full DOM + URL + metadata account detector executed inside the content script.
 */
export function detectAccountInDocument(
  rawUrl: string,
  doc: Document
): DetectedAccount | null {
  const fromUrl = detectAccountFromUrl(rawUrl);
  const u = safeUrl(rawUrl);
  if (!u) return fromUrl;
  const host = u.hostname.toLowerCase().replace(/^www\.|^m\./, "");

  // X (Twitter): enrich display name from DOM if available
  if (host === "x.com" || host === "twitter.com") {
    if (fromUrl) {
      const userNameEl = doc.querySelector('[data-testid="User-Name"] span');
      const display = userNameEl?.textContent?.trim();
      if (display && display.length <= 40) {
        return { ...fromUrl, displayName: `${display} (${fromUrl.handle})` };
      }
      return fromUrl;
    }
  }

  // Instagram: on /p/, /reel/, /reels/, /tv/ pages inspect DOM author anchor
  if (host === "instagram.com") {
    if (fromUrl) return fromUrl;
    const headerLinks = Array.from(
      doc.querySelectorAll<HTMLAnchorElement>('article header a[href^="/"], main header a[href^="/"]')
    );
    for (const a of headerLinks) {
      const href = a.getAttribute("href") || "";
      const match = href.match(/^\/([A-Za-z0-9._]{1,40})\/?(?:\?.*)?$/);
      if (match && !IG_RESERVED.has(match[1].toLowerCase())) {
        const h = match[1];
        return {
          site: "Instagram",
          handle: `@${h}`,
          displayName: `@${h}`,
          url: `https://www.instagram.com/${h}/`,
          source: "dom",
        };
      }
    }
    // Meta tag fallback (og:title often contains `Name (@handle)`)
    const ogTitle = doc.querySelector('meta[property="og:title"]')?.getAttribute("content") || "";
    const handleMatch = ogTitle.match(/\(@([A-Za-z0-9._]{1,40})\)/);
    if (handleMatch) {
      const h = handleMatch[1];
      return {
        site: "Instagram",
        handle: `@${h}`,
        displayName: `@${h}`,
        url: `https://www.instagram.com/${h}/`,
        source: "meta",
      };
    }
  }

  // Pixiv: on /artworks/{id} pages extract artist link `/users/{id}`
  if (host === "pixiv.net") {
    if (fromUrl) {
      const h1 = doc.querySelector("h1")?.textContent?.trim();
      if (h1 && h1.length <= 40 && !/^\d+$/.test(h1)) {
        return { ...fromUrl, displayName: h1 };
      }
      return fromUrl;
    }
    const artistLinks = Array.from(
      doc.querySelectorAll<HTMLAnchorElement>('aside a[href*="/users/"], main a[href*="/users/"]')
    );
    for (const a of artistLinks) {
      const href = a.getAttribute("href") || "";
      const match = href.match(/\/users\/(\d+)/);
      if (match) {
        const id = match[1];
        const label = a.textContent?.trim() || "";
        return {
          site: "Pixiv",
          handle: `users/${id}`,
          displayName: label && label.length <= 40 ? label : `Pixiv #${id}`,
          url: `https://www.pixiv.net/users/${id}`,
          source: "dom",
        };
      }
    }
  }

  // YouTube: on /watch, /shorts, /live extract channel link DOM
  if (host === "youtube.com") {
    if (fromUrl) {
      const nameEl = doc.querySelector(
        "ytd-channel-name #text, meta[itemprop='name']"
      );
      const label =
        nameEl?.textContent?.trim() ||
        (nameEl as HTMLMetaElement | null)?.getAttribute?.("content")?.trim();
      if (label && label.length <= 50) {
        return { ...fromUrl, displayName: `${label} (${fromUrl.handle})` };
      }
      return fromUrl;
    }
    const ownerLink = doc.querySelector<HTMLAnchorElement>(
      'ytd-video-owner-renderer a.yt-simple-endpoint[href^="/@"], ytd-video-owner-renderer a.yt-simple-endpoint[href^="/channel/"], ytd-reel-player-header-renderer a[href^="/@"], #owner a[href^="/@"], #owner a[href^="/channel/"]'
    );
    if (ownerLink) {
      const href = ownerLink.getAttribute("href") || "";
      const cleanHref = href.split("?")[0].replace(/\/+$/, "");
      const label = ownerLink.textContent?.trim() || cleanHref.replace(/^\//, "");
      if (cleanHref.startsWith("/@") || cleanHref.startsWith("/channel/")) {
        const seg = cleanHref.replace(/^\/channel\//, "").replace(/^\//, "");
        return {
          site: "YouTube",
          handle: seg,
          displayName: label || seg,
          url: `https://www.youtube.com${cleanHref}`,
          source: "dom",
        };
      }
    }
    const linkAuthor = doc.querySelector<HTMLLinkElement>('span[itemprop="author"] link[itemprop="url"]');
    if (linkAuthor?.href) {
      const detected = detectAccountFromUrl(linkAuthor.href);
      if (detected) {
        const name = doc.querySelector('span[itemprop="author"] link[itemprop="name"]')?.getAttribute("content");
        return {
          ...detected,
          displayName: name ? `${name} (${detected.handle})` : detected.displayName,
          source: "meta",
        };
      }
    }
  }

  if (fromUrl) return fromUrl;

  // Generic fallback: <link rel="author">, <meta property="article:author">, <link rel="canonical">
  const authorHref =
    doc.querySelector<HTMLLinkElement>('link[rel="author"]')?.href ||
    doc.querySelector<HTMLMetaElement>('meta[property="article:author"]')?.content;
  if (authorHref && /^https?:\/\//i.test(authorHref)) {
    const metaAuthorName =
      doc.querySelector<HTMLMetaElement>('meta[name="author"]')?.content?.trim() || "";
    const parsedAuthor = safeUrl(authorHref);
    if (parsedAuthor) {
      const handle = cleanHandle(
        metaAuthorName || parsedAuthor.pathname.split("/").filter(Boolean).pop() || parsedAuthor.hostname
      );
      return {
        site: parsedAuthor.hostname.replace(/^www\./, ""),
        handle,
        displayName: metaAuthorName || handle,
        url: authorHref,
        source: "meta",
      };
    }
  }

  const canonical = doc.querySelector<HTMLLinkElement>('link[rel="canonical"]')?.href;
  if (canonical && canonical !== rawUrl) {
    const fromCanonical = detectAccountFromUrl(canonical);
    if (fromCanonical) return { ...fromCanonical, source: "meta" };
  }

  return null;
}
