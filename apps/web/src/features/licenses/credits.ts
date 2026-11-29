/**
 * What the web app is made from that asks to be credited: the data on the map
 * and in place names, the fonts, the icons and the libraries in the bundle.
 * `/settings/licenses` lists it. A new dependency of the web app or of the
 * packages it bundles needs a line here: `credits.test.ts` checks that every
 * one is listed, with the licence its package declares.
 */

/** SPDX identifiers of the licences in use, and where each one can be read. */
export const LICENSES = {
  "ODbL-1.0": "https://opendatacommons.org/licenses/odbl/1-0/",
  "CC-BY-4.0": "https://creativecommons.org/licenses/by/4.0/",
  "OFL-1.1": "https://openfontlicense.org/open-font-license-official-text/",
  "Public Domain": "https://www.naturalearthdata.com/about/terms-of-use/",
  MIT: "https://opensource.org/license/mit",
  ISC: "https://opensource.org/license/isc-license-txt",
  "Apache-2.0": "https://www.apache.org/licenses/LICENSE-2.0",
  "BSD-3-Clause": "https://opensource.org/license/bsd-3-clause",
  "Unicode-3.0": "https://www.unicode.org/license.txt",
} as const;

export type License = keyof typeof LICENSES;

export interface Credit {
  name: string;
  url: string;
  /** The copyright line the licence asks to keep, when it names one. */
  holder?: string;
  licenses: License[];
  /** The npm package it comes in, for the check against the dependencies. */
  package?: string;
  /** What Tokuly uses it for: a key of `licenses:use`. */
  use?: string;
}

export const CREDIT_GROUPS: { id: "data" | "fonts" | "icons" | "libraries"; credits: Credit[] }[] =
  [
    {
      id: "data",
      credits: [
        {
          name: "OpenStreetMap",
          url: "https://www.openstreetmap.org/copyright",
          holder: "© OpenStreetMap contributors",
          licenses: ["ODbL-1.0"],
          use: "map",
        },
        {
          name: "Protomaps Basemaps",
          url: "https://github.com/protomaps/basemaps",
          holder: "© Protomaps",
          licenses: ["BSD-3-Clause"],
          package: "@protomaps/basemaps",
          use: "mapStyle",
        },
        {
          name: "Unicode CLDR",
          url: "https://cldr.unicode.org/",
          holder: "© 1991-2025 Unicode, Inc.",
          licenses: ["Unicode-3.0"],
          use: "emojiNames",
        },
        {
          name: "GeoNames",
          url: "https://www.geonames.org/",
          holder: "© GeoNames",
          licenses: ["CC-BY-4.0"],
          use: "placeNames",
        },
        {
          name: "Natural Earth",
          url: "https://www.naturalearthdata.com/",
          licenses: ["Public Domain"],
          use: "regions",
        },
        {
          name: "timezone-boundary-builder",
          url: "https://github.com/evansiroky/timezone-boundary-builder",
          holder: "© OpenStreetMap contributors",
          licenses: ["ODbL-1.0"],
          use: "timeZones",
        },
      ],
    },
    {
      id: "fonts",
      credits: [
        {
          name: "M PLUS Rounded 1c",
          url: "https://github.com/coz-m/MPLUS_FONTS",
          holder: "© The Rounded M+ Project Authors",
          licenses: ["OFL-1.1"],
          package: "@fontsource/m-plus-rounded-1c",
          use: "appFont",
        },
        {
          name: "Noto Sans",
          url: "https://github.com/protomaps/basemaps-assets",
          holder: "© The Noto Project Authors",
          licenses: ["OFL-1.1"],
          use: "mapLabels",
        },
      ],
    },
    {
      id: "icons",
      credits: [
        {
          name: "Lucide",
          url: "https://lucide.dev/",
          holder: "© Lucide Icons and Contributors",
          licenses: ["ISC"],
          package: "lucide-react",
          use: "appIcons",
        },
        {
          name: "Tangrams icons",
          url: "https://github.com/tangrams/icons",
          holder: "© Mapzen",
          licenses: ["MIT"],
          use: "mapIcons",
        },
      ],
    },
    {
      id: "libraries",
      credits: [
        library("Base UI", "@base-ui/react", "https://base-ui.com/", "MIT"),
        library("Connect", "@connectrpc/connect", "https://connectrpc.com/", "Apache-2.0"),
        library(
          "Connect for the web",
          "@connectrpc/connect-web",
          "https://connectrpc.com/",
          "Apache-2.0",
        ),
        library(
          "content-security-policy-builder",
          "content-security-policy-builder",
          "https://github.com/helmetjs/content-security-policy-builder",
          "MIT",
        ),
        library("Culori", "culori", "https://culorijs.org/", "MIT"),
        library("dnd kit", "@dnd-kit/core", "https://dndkit.com/", "MIT"),
        library("dnd kit Accessibility", "@dnd-kit/accessibility", "https://dndkit.com/", "MIT"),
        library("dnd kit Sortable", "@dnd-kit/sortable", "https://dndkit.com/", "MIT"),
        library("dnd kit Utilities", "@dnd-kit/utilities", "https://dndkit.com/", "MIT"),
        library("d3-scale", "d3-scale", "https://d3js.org/d3-scale", "ISC"),
        library("d3-shape", "d3-shape", "https://d3js.org/d3-shape", "ISC"),
        library("date-fns", "date-fns", "https://date-fns.org/", "MIT"),
        library("date-fns tz", "@date-fns/tz", "https://github.com/date-fns/tz", "MIT"),
        library("date-fns UTC", "@date-fns/utc", "https://github.com/date-fns/utc", "MIT"),
        library("cookie", "cookie", "https://github.com/jshttp/cookie", "MIT"),
        library(
          "FormatJS Intl LocaleMatcher",
          "@formatjs/intl-localematcher",
          "https://formatjs.github.io/",
          "MIT",
        ),
        library("Emojibase data", "emojibase-data", "https://emojibase.dev/", "MIT"),
        library(
          "Polyline codec",
          "@googlemaps/polyline-codec",
          "https://github.com/googlemaps/js-polyline-codec",
          "Apache-2.0",
        ),
        library("H3", "h3-js", "https://h3geo.org/", "Apache-2.0"),
        library("hls.js", "hls.js", "https://github.com/video-dev/hls.js", "Apache-2.0"),
        library("idb", "idb", "https://github.com/jakearchibald/idb", "ISC"),
        library(
          "ical-generator",
          "ical-generator",
          "https://github.com/sebbo2002/ical-generator",
          "MIT",
        ),
        library("i18next", "i18next", "https://www.i18next.com/", "MIT"),
        library("ipaddr.js", "ipaddr.js", "https://github.com/whitequark/ipaddr.js", "MIT"),
        library(
          "dotLottie Web",
          "@lottiefiles/dotlottie-web",
          "https://github.com/LottieFiles/dotlottie-web",
          "MIT",
        ),
        library(
          "mdast-util-to-string",
          "mdast-util-to-string",
          "https://github.com/syntax-tree/mdast-util-to-string",
          "MIT",
        ),
        library("Linkify", "linkifyjs", "https://linkify.js.org/", "MIT"),
        library("LiveKit", "livekit-client", "https://livekit.io/", "Apache-2.0"),
        library("Media Chrome", "media-chrome", "https://www.media-chrome.org/", "MIT"),
        library("MapLibre GL JS", "maplibre-gl", "https://maplibre.org/", "BSD-3-Clause"),
        library(
          "MapLibre Style Spec",
          "@maplibre/maplibre-gl-style-spec",
          "https://maplibre.org/",
          "ISC",
        ),
        library("Motion", "motion", "https://motion.dev/", "MIT"),
        library("negotiator", "negotiator", "https://github.com/jshttp/negotiator", "MIT"),
        library("Nitro", "nitro", "https://nitro.build/", "MIT"),
        library(
          "Protobuf-ES",
          "@bufbuild/protobuf",
          "https://github.com/bufbuild/protobuf-es",
          "Apache-2.0",
          "BSD-3-Clause",
        ),
        library(
          "protovalidate-es",
          "@bufbuild/protovalidate",
          "https://github.com/bufbuild/protovalidate-es",
          "Apache-2.0",
        ),
        library("node-qrcode", "qrcode", "https://github.com/soldair/node-qrcode", "MIT"),
        library("p-retry", "p-retry", "https://github.com/sindresorhus/p-retry", "MIT"),
        library(
          "pretty-bytes",
          "pretty-bytes",
          "https://github.com/sindresorhus/pretty-bytes",
          "MIT",
        ),
        library("React", "react", "https://react.dev/", "MIT"),
        library("React DOM", "react-dom", "https://react.dev/", "MIT"),
        library(
          "react-easy-crop",
          "react-easy-crop",
          "https://github.com/ValentinH/react-easy-crop",
          "MIT",
        ),
        library(
          "react-hotkeys-hook",
          "react-hotkeys-hook",
          "https://react-hotkeys-hook.vercel.app/",
          "MIT",
        ),
        library("react-i18next", "react-i18next", "https://react.i18next.com/", "MIT"),
        library(
          "react-markdown",
          "react-markdown",
          "https://github.com/remarkjs/react-markdown",
          "MIT",
        ),
        library(
          "remark-breaks",
          "remark-breaks",
          "https://github.com/remarkjs/remark-breaks",
          "MIT",
        ),
        library("remark-gfm", "remark-gfm", "https://github.com/remarkjs/remark-gfm", "MIT"),
        library("remark-parse", "remark-parse", "https://remark.js.org/", "MIT"),
        library("SimpleWebAuthn", "@simplewebauthn/browser", "https://simplewebauthn.dev/", "MIT"),
        library("Supercluster", "supercluster", "https://github.com/mapbox/supercluster", "ISC"),
        library("scure-base", "@scure/base", "https://github.com/paulmillr/scure-base", "MIT"),
        library("Sonner", "sonner", "https://sonner.emilkowal.ski/", "MIT"),
        library("TanStack Form", "@tanstack/react-form", "https://tanstack.com/form", "MIT"),
        library("TanStack Query", "@tanstack/react-query", "https://tanstack.com/query", "MIT"),
        library("TanStack Query Core", "@tanstack/query-core", "https://tanstack.com/query", "MIT"),
        library("TanStack Router", "@tanstack/react-router", "https://tanstack.com/router", "MIT"),
        library("TanStack Start", "@tanstack/react-start", "https://tanstack.com/start", "MIT"),
        library(
          "TanStack Virtual",
          "@tanstack/react-virtual",
          "https://tanstack.com/virtual",
          "MIT",
        ),
        library(
          "structured-headers",
          "structured-headers",
          "https://github.com/evert/structured-header",
          "MIT",
        ),
        library("ThumbHash", "thumbhash", "https://github.com/evanw/thumbhash", "MIT"),
        library(
          "class-variance-authority",
          "class-variance-authority",
          "https://cva.style/",
          "Apache-2.0",
        ),
        library("clsx", "clsx", "https://github.com/lukeed/clsx", "MIT"),
        library(
          "tailwind-merge",
          "tailwind-merge",
          "https://github.com/dcastil/tailwind-merge",
          "MIT",
        ),
        library("Turf circle", "@turf/circle", "https://turfjs.org/", "MIT"),
        library("Turf distance", "@turf/distance", "https://turfjs.org/", "MIT"),
        library("unified", "unified", "https://unifiedjs.com/", "MIT"),
        library("Valibot", "valibot", "https://valibot.dev/", "MIT"),
        library("use-debounce", "use-debounce", "https://github.com/xnimorz/use-debounce", "MIT"),
        library("WanaKana", "wanakana", "https://wanakana.com/", "MIT"),
        library("Workbox", "workbox-window", "https://developer.chrome.com/docs/workbox", "MIT"),
        library(
          "Yet Another React Lightbox",
          "yet-another-react-lightbox",
          "https://yet-another-react-lightbox.com/",
          "MIT",
        ),
        library("Zustand", "zustand", "https://github.com/pmndrs/zustand", "MIT"),
      ],
    },
  ];

function library(name: string, pkg: string, url: string, ...licenses: License[]): Credit {
  return { name, url, licenses, package: pkg };
}
