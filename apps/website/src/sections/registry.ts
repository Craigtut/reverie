// The ordered list of page sections and their heights (in viewport units), and
// the math that turns them into a scrollable layout. Heights are in `vh` so the
// page is responsive: the DOM scroll spacer is `totalVh * 100vh` tall, and the
// canvas places each section's content at a world-y derived from the live
// viewport height. One source of truth for both the DOM spacer and the scene.
//
// Each section carries two heights. Below the mobile breakpoint the mockups
// reflow to stacked, single-column arrangements (copy above graphic, grids
// collapsed) which are taller than their side-by-side desktop versions, so a
// section needs a taller slot to hold its content without bleeding into its
// neighbours. `vhMobile` is that taller slot; it falls back to `vh` when unset.
// The active table is chosen from the live viewport width via the SAME
// breakpoint (BP.md) that gates the horizontal reflow, so the two never
// disagree at some in-between width.

import { clamp01 } from '../canvas/scroll';
import { tierFor, type Tier } from '../canvas/useViewport';

export interface SectionDef {
  id: SectionId;
  // Section height as a multiple of the viewport height (wide / desktop).
  vh: number;
  // Taller slot used below the mobile breakpoint, where the mockup stacks.
  // Falls back to `vh`.
  vhMobile?: number;
}

export type SectionId =
  | 'hero'
  | 'wrangle'
  | 'home'
  | 'work'
  | 'harness'
  | 'connect'
  | 'devices'
  | 'mobile'
  | 'faq'
  | 'close';

// Order = top-to-bottom on the page. The hero is exactly one viewport so it sits
// at world origin at scroll 0 (matching the boot choreography). Everything below
// runs tighter than a full viewport per section on desktop, so the page flows
// instead of leaving a dead screen of space between each idea. On mobile the
// stacked layouts need more room, hence the taller vhMobile values.
export const SECTIONS: SectionDef[] = [
  { id: 'hero', vh: 1, vhMobile: 1 },
  { id: 'wrangle', vh: 0.92, vhMobile: 1.0 },
  { id: 'home', vh: 1, vhMobile: 1.3 },
  { id: 'work', vh: 0.92, vhMobile: 1.15 },
  { id: 'harness', vh: 0.8, vhMobile: 0.9 },
  { id: 'connect', vh: 0.9, vhMobile: 1.1 },
  { id: 'devices', vh: 0.92, vhMobile: 1.2 },
  { id: 'mobile', vh: 0.82, vhMobile: 1.12 },
  // Taller than a feature beat: eight Q/A pairs need the room, and it reads as
  // prose the visitor slows down for before the close. On mobile they go to one
  // column, so the slot still has to grow, just not as much.
  { id: 'faq', vh: 1.0, vhMobile: 1.6 },
  { id: 'close', vh: 0.95, vhMobile: 0.9 },
];

// Per-tier derived tables: the height, cumulative top offset, and grand total.
// Precomputed once per tier so the per-frame layout math is just map lookups.
interface Layout {
  height: Record<string, number>;
  top: Record<string, number>;
  total: number;
}

function buildLayout(pick: (s: SectionDef) => number): Layout {
  const height: Record<string, number> = {};
  const top: Record<string, number> = {};
  let acc = 0;
  for (const s of SECTIONS) {
    height[s.id] = pick(s);
    top[s.id] = acc;
    acc += height[s.id];
  }
  return { height, top, total: acc };
}

const LAYOUTS: Record<Tier, Layout> = {
  wide: buildLayout(s => s.vh),
  mobile: buildLayout(s => s.vhMobile ?? s.vh),
};

const layoutFor = (viewportW: number): Layout => LAYOUTS[tierFor(viewportW)];

// Total page height as a multiple of the viewport, for the active tier (drives
// the DOM spacer). Pass the live viewport width so the spacer matches the tier
// the canvas is laying out.
export function totalVh(viewportW: number): number {
  return layoutFor(viewportW).total;
}

// The group-local world-y (px, y-up, origin-center) at which a section's content
// must sit so that, when the page is scrolled to center that section, the content
// lands at world origin (the viewport center). Derivation in build-architecture.md:
//   localY = viewportH/2 - docCenter,  docCenter = (topVh + heightVh/2) * viewportH
export function sectionCenterLocalY(id: SectionId, viewportH: number, viewportW: number): number {
  const L = layoutFor(viewportW);
  const docCenterVh = L.top[id] + L.height[id] / 2;
  return viewportH * (0.5 - docCenterVh);
}

// Total scrollable distance in px (page height minus one viewport).
export function scrollRangePx(viewportH: number, viewportW: number): number {
  return Math.max(1, (totalVh(viewportW) - 1) * viewportH);
}

// A section's slot height in px for the active tier. The Thread uses this to
// place its filaments in the seam between two sections' content, which grows
// when the mobile layouts stack.
export function sectionHeightPx(id: SectionId, viewportH: number, viewportW: number): number {
  return layoutFor(viewportW).height[id] * viewportH;
}

// 0..1 reveal for a section, from how centered it is in the viewport. 0 while it
// is more than ~half a viewport away (above or below), ramping to 1 at center.
// Used to fade/rise a section's content in as it enters.
export function sectionReveal(
  id: SectionId,
  scrollPx: number,
  viewportH: number,
  viewportW: number,
): number {
  const L = layoutFor(viewportW);
  const docCenterPx = (L.top[id] + L.height[id] / 2) * viewportH;
  const viewportCenterPx = scrollPx + viewportH / 2;
  const distance = Math.abs(docCenterPx - viewportCenterPx);
  // Fully revealed within a quarter-viewport of center; gone by ~three-quarters.
  return clamp01(1 - (distance - viewportH * 0.25) / (viewportH * 0.5));
}
