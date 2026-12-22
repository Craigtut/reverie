# Website architecture

How the landing page at runreverie.com is built. Read the source in [`apps/website`](../../apps/website) before changing it; this doc explains the constraints the code is shaped around.

## One canvas, one post pass

Everything visible on the landing page renders in a single WebGL canvas. A CRT and glass post-process runs over the whole scene, and it is part of the brand, so product mockups cannot be DOM elements layered over the canvas: they would sit outside the pass and break the look.

`src/canvas/crt/Post.tsx` owns the render loop (`useFrame(cb, 1)`; priority 1 disables react-three-fiber's automatic render). Each frame it renders the scene to a render target, runs grain and bloom passes, then composites through the barrel warp to the screen, easing its live parameters toward a target held in a Zustand store (`crtStore.ts`).

Consequences:

- **The Reverie UI is rebuilt in [`@react-three/uikit`](https://github.com/pmndrs/uikit)** inside the scene: flexbox `Container`, `Text` and `Root`, with pointer events for hover and click. These are illustrative recreations, not the shipping app. Terminal panes are static styled text (`FauxTerminal`), never a live terminal.
- **The camera is orthographic, one world unit to one CSS pixel**, y up, origin at the center (`Stage.tsx`). uikit roots run at `pixelSize={1}`, so mockups are authored in pixel-honest sizes that match the desktop app.
- **Per-frame state lives in mutable singletons** (`intro.ts`, `scroll.ts`, `boot/loadSignal.ts`) read inside `useFrame`, not React state, so the tree does not re-render every frame.
- **uikit updates at the default priority (0)**, before `Post` (1). uikit mutates meshes; `Post` renders them.

`Stage.tsx` code-splits the heavy half of the scene (`WorldContent.tsx`: every uikit section and the drei hero headline) so the boot can start before it arrives.

## The intro

`Director.tsx` drives the intro timeline in `intro.ts`: the CRT powers on into a cranked boot look, then settles to the always-on glass look as the hero reveals. The handoff waits for the content chunk to load (`loadSignal`), not a fixed timestamp. The page scroll stays locked until the hero has risen in, and the site header fades in afterwards (`html.hero-ready`).

`?bootT=0.42` pins the intro clock at a given second in development, to inspect one moment of the power-on.

## Scroll and layout

The document scrolls; the canvas stays fixed on top of it.

- **A DOM spacer** in the index route is as tall as the page, so the browser owns scrolling. On pointer devices [Lenis](https://github.com/darkroomengineering/lenis) smooths the wheel. Touch devices scroll natively (`useSmoothScroll.ts`); Lenis's synthetic touch scrolling felt laggy on phones.
- **`ScrollRig`** copies the scroll offset into a `<World>` group each frame. Sections sit at increasing negative world y, so scrolling brings lower sections to the center. The dot field stays outside `<World>`, fixed to the camera as a backdrop.
- **`sections/registry.ts`** lists the sections in order with heights in viewport units, plus a taller `vhMobile` slot for the stacked mobile layouts. It is the single source for both the spacer height and each section's world position. `sectionReveal` maps scroll progress within a section to a 0..1 reveal.
- **Responsive layout** is mobile-first inside uikit (`SectionFrame`, `MockupRoot`, `useViewport`): one stacked column that switches to side-by-side at the `md` breakpoint, the same breakpoint the registry uses to pick heights.

## The HTML fallback carries accessibility and SEO

The canvas is opaque to crawlers and screen readers, so the page ships a real HTML version of itself.

- **`components/Fallback.tsx` is the page, not a hidden layer.** It renders semantic markup (header, `h1`, one `section` per canvas section, the FAQ, a footer) and is visible by default. With no JavaScript or no WebGL2, it is what visitors get. Never turn it into an `sr-only` or clipped layer: search engines treat off-screen text as hidden-text abuse.
- **The canvas is an enhancement.** An inline `<head>` script sets `html.canvas-on` when WebGL2 exists (`routes/__root.tsx`). `routes/index.tsx` re-checks by creating a real context on mount and drops the class if the GPU refuses. Only then does CSS take `.fb-frame` out of the document flow, so the scroll spacer stays the only source of page height. The canvas is `aria-hidden`; the fallback stays in the accessibility tree either way.
- **A boot curtain** covers the fallback from first paint until the CRT is on screen, so the HTML page never flashes before the canvas takes over (`canvas/ready.ts`).
- **`src/content/page.ts` is the single source of landing-page copy.** Both the uikit sections and the fallback import it, so they cannot drift. Strings there must be ASCII: the in-canvas MSDF font atlas has no glyphs for curly quotes, arrows or dashes.

Head metadata, the canonical URL, Open Graph and Twitter cards, and the JSON-LD graph (Organization, WebSite, WebPage, SoftwareApplication, FAQPage) are derived in `src/brand/site.ts` from one `SITE_URL`. Set `VITE_SITE_URL` at build time for a preview deploy so it never claims the production canonical. FAQ copy changes in `page.ts` flow to both the rendered answers and the FAQPage data, which must match.

## Docs and changelog pages

`/docs/*` and `/changelog` are ordinary DOM pages (`components/Reader.tsx`, `styles/reader.css`) without the canvas or the boot. Their Markdown lives in `content/`, catalogued in `content/site.json`.

`content/plugin.ts` is a Vite plugin that compiles the catalog at build time behind the `virtual:reverie-content` module. Each page ships as a small JSON chunk and prerenders to static HTML. The build fails when a page has no `#` title, links to a Markdown file outside the catalog, or links to a heading that does not exist. Relative links between Markdown files become site links, so the files also read correctly on GitHub.

## Theming and tokens

`src/brand/tokens.ts` holds the dark and light palettes, taken from the desktop app. uikit components read hex values from the active palette (`brand/theme.ts`); never hard-code a color in a component. Status colors are the only color, as in the app ([`design-vision.md`](../design-vision.md)). Harness glyphs keep their own brand colors.

Fonts: the uikit text uses MSDF atlases bundled by `@pmndrs/msdfonts` (Inter, and Source Code Pro standing in for JetBrains Mono), so canvas text needs no network fetch. The DOM pages self-host Inter under `public/fonts/`. Those filenames are not content-hashed and are cached as immutable, so rename a font file rather than overwrite it.

## Rules for new graphics

- Every animated graphic has a static end state that tells the same story under `prefers-reduced-motion`.
- Every hover affordance has a tap equivalent.
- Looping simulations pause when their section is off screen.
- Demos are scripted with fixed timing, so they read the same every time.
- Never animate inside a faux terminal; motion belongs to the shell layer, as in the product.
- Check every section in both themes.
- Keep uikit node counts low: one text node per terminal row, not per cell.

## Build and hosting

TanStack Start runs in static prerender mode (`vite.config.ts`), crawling links from `/` so every route becomes an HTML file in `dist/client`. Three build settings are load-bearing:

- `keepNames`: uikit registers components by class name at runtime, and minification would collapse them onto one name and crash the canvas in production only.
- `dedupe: ['react', 'react-dom']` and `ssr.noExternal` for the 3D stack: react-three-fiber's reconciler breaks if two React copies load.

`wrangler.jsonc` deploys an assets-only Cloudflare Worker (no `main` script, so requests are not billed as Worker invocations) on the apex and `www`. Unknown paths return a real 404 rather than the homepage. `public/_headers` caches hashed assets and fonts for a year and sets security headers; Cloudflare merges matching header rules rather than picking the most specific, so `Cache-Control` is only set on paths that never overlap.
