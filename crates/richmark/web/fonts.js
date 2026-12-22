const FONT_SOURCES = [
  {
    local: "./fonts/IBMPlexSans-Regular.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/IBM/plex@master/packages/plex-sans/fonts/complete/ttf/IBMPlexSans-Regular.ttf",
  },
  {
    local: "./fonts/IBMPlexSans-SemiBold.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/IBM/plex@master/packages/plex-sans/fonts/complete/ttf/IBMPlexSans-SemiBold.ttf",
  },
  {
    local: "./fonts/IBMPlexSans-Bold.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/IBM/plex@master/packages/plex-sans/fonts/complete/ttf/IBMPlexSans-Bold.ttf",
  },
  {
    local: "./fonts/IBMPlexSans-Italic.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/IBM/plex@master/packages/plex-sans/fonts/complete/ttf/IBMPlexSans-Italic.ttf",
  },
  {
    local: "./fonts/IBMPlexSans-BoldItalic.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/IBM/plex@master/packages/plex-sans/fonts/complete/ttf/IBMPlexSans-BoldItalic.ttf",
  },
  {
    local: "./fonts/IBMPlexSerif-Regular.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexserif/IBMPlexSerif-Regular.ttf",
  },
  {
    local: "./fonts/IBMPlexSerif-Bold.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexserif/IBMPlexSerif-Bold.ttf",
  },
  {
    local: "./fonts/IBMPlexSerif-Italic.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexserif/IBMPlexSerif-Italic.ttf",
  },
  {
    local: "./fonts/IBMPlexSerif-BoldItalic.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexserif/IBMPlexSerif-BoldItalic.ttf",
  },
  {
    local: "./fonts/IBMPlexMono-Regular.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexmono/IBMPlexMono-Regular.ttf",
  },
  {
    local: "./fonts/IBMPlexMono-Bold.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexmono/IBMPlexMono-Bold.ttf",
  },
  {
    local: "./fonts/IBMPlexMono-Italic.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexmono/IBMPlexMono-Italic.ttf",
  },
  {
    local: "./fonts/NotoSansHebrew.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/notosanshebrew/NotoSansHebrew%5Bwdth%2Cwght%5D.ttf",
  },
  {
    local: "./fonts/NotoSansArabic.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/notosansarabic/NotoSansArabic%5Bwdth%2Cwght%5D.ttf",
  },
  {
    local: "./fonts/NotoSansSymbols2-Regular.ttf",
    cdn: "https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/notosanssymbols2/NotoSansSymbols2-Regular.ttf",
  },
];

async function tryFetchFont(url) {
  try {
    const response = await fetch(url);
    if (!response.ok) {
      return null;
    }
    const contentType = response.headers.get("content-type") || "";
    if (contentType.includes("text/html")) {
      return null;
    }
    return new Uint8Array(await response.arrayBuffer());
  } catch (_error) {
    return null;
  }
}

export async function fetchDefaultFonts() {
  const [primary, ...rest] = FONT_SOURCES;
  const localPrimary = await tryFetchFont(primary.local);
  const useLocal = localPrimary !== null;

  const primaryBytes = localPrimary ?? (await tryFetchFont(primary.cdn));
  if (!primaryBytes) {
    throw new Error(`Could not load required font: ${primary.local}`);
  }

  const otherBytes = await Promise.all(
    rest.map(async (source) => {
      const urls = useLocal ? [source.local, source.cdn] : [source.cdn];
      for (const url of urls) {
        const bytes = await tryFetchFont(url);
        if (bytes) {
          return [source.local.split("/").pop(), bytes];
        }
      }
      console.warn(`Optional font unavailable: ${source.local}`);
      return null;
    }),
  );

  return Object.fromEntries([
    [primary.local.split("/").pop(), primaryBytes],
    ...otherBytes.filter((entry) => entry !== null),
  ]);
}
