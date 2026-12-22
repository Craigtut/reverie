import { Icon } from '@react-three/uikit';

// Small stroke icons in the Phosphor style (thin, round-capped, 24-box) for the
// places a literal glyph beats a text label: project folders, git, the mic.
// Stroke SVGs render fine through uikit's Icon (same pipeline uikit-lucide uses).

const FOLDER_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><path d="M3.5 6.75 C3.5 6.2 3.95 5.75 4.5 5.75 H8.6 C8.9 5.75 9.18 5.88 9.37 6.11 L10.5 7.5 H19.5 C20.05 7.5 20.5 7.95 20.5 8.5 V17.25 C20.5 17.8 20.05 18.25 19.5 18.25 H4.5 C3.95 18.25 3.5 17.8 3.5 17.25 Z" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/></svg>`;

const GIT_BRANCH_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><circle cx="6.5" cy="5.5" r="2.3" stroke="currentColor" stroke-width="1.6"/><circle cx="6.5" cy="18.5" r="2.3" stroke="currentColor" stroke-width="1.6"/><circle cx="17.5" cy="7" r="2.3" stroke="currentColor" stroke-width="1.6"/><path d="M6.5 7.8 V16.2" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><path d="M17.5 9.3 C17.5 13.6 12.5 12.8 8.9 16.6" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>`;

const MIC_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><rect x="9.2" y="3.5" width="5.6" height="10" rx="2.8" stroke="currentColor" stroke-width="1.6"/><path d="M5.5 11.5 a6.5 6.5 0 0 0 13 0" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><path d="M12 18 V20.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>`;

function makeIcon(svg: string) {
  return function StrokeIcon({ size = 16, color }: { size?: number; color?: string }) {
    return <Icon text={svg} width={size} height={size} color={color} flexShrink={0} />;
  };
}

export const FolderIcon = makeIcon(FOLDER_SVG);
export const GitBranchIcon = makeIcon(GIT_BRANCH_SVG);
export const MicIcon = makeIcon(MIC_SVG);
