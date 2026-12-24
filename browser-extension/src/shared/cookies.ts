export interface ExtractedCookies {
  domain: string;
  cookieCount: number;
  netscapeContent: string;
}

function getBaseDomain(hostname: string): string {
  const clean = hostname.toLowerCase().replace(/^www\./, "").replace(/^\.+/, "");
  const parts = clean.split(".").filter(Boolean);
  if (parts.length <= 2) return clean;
  // Handle common two-level public suffixes (e.g. co.jp, co.kr, com.br)
  const lastTwo = parts.slice(-2).join(".");
  if (/^(co|ne|or|ac|go|com|net|org)\.[a-z]{2}$/.test(lastTwo) && parts.length >= 3) {
    return parts.slice(-3).join(".");
  }
  return parts.slice(-2).join(".");
}

function formatNetscapeCookieLine(c: chrome.cookies.Cookie): string {
  const domain = c.domain.startsWith(".") || !c.hostOnly ? c.domain : c.domain;
  const prefix = c.httpOnly ? "#HttpOnly_" : "";
  const includeSubdomains = c.domain.startsWith(".") ? "TRUE" : "FALSE";
  const path = c.path || "/";
  const secure = c.secure ? "TRUE" : "FALSE";
  const expiry =
    c.session || typeof c.expirationDate !== "number"
      ? 0
      : Math.max(0, Math.floor(c.expirationDate));
  return `${prefix}${domain}\t${includeSubdomains}\t${path}\t${secure}\t${expiry}\t${c.name}\t${c.value}`;
}

/**
 * Extracts cookies for `targetUrl` (plus base parent domain cookies for subdomains
 * such as `x.com` / `api.x.com` or `www.instagram.com`) and formats Netscape `cookies.txt`.
 */
export async function extractNetscapeCookiesForUrl(
  targetUrl: string
): Promise<ExtractedCookies> {
  const parsed = new URL(targetUrl);
  const hostname = parsed.hostname.toLowerCase();
  const baseDomain = getBaseDomain(hostname);

  const [byUrl, byDomain] = await Promise.all([
    chrome.cookies.getAll({ url: targetUrl }).catch(() => [] as chrome.cookies.Cookie[]),
    chrome.cookies.getAll({ domain: baseDomain }).catch(() => [] as chrome.cookies.Cookie[]),
  ]);

  const seen = new Map<string, chrome.cookies.Cookie>();
  for (const c of [...byUrl, ...byDomain]) {
    const key = `${c.domain}|${c.path}|${c.name}`;
    if (!seen.has(key)) {
      seen.set(key, c);
    }
  }

  const rows = Array.from(seen.values());
  const lines = ["# Netscape HTTP Cookie File", ...rows.map(formatNetscapeCookieLine)];
  return {
    domain: baseDomain,
    cookieCount: rows.length,
    netscapeContent: `${lines.join("\n")}\n`,
  };
}
