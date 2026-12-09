import type { LucideProps } from 'lucide-react';
/** Same Bézier silhouette as StudioGlyph("运行") in StudioUi.kt. */
export function Whale({ size = 24, strokeWidth = 1.75, ...props }: LucideProps) {
  return <svg xmlns="http://www.w3.org/2000/svg" width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={strokeWidth} strokeLinecap="round" strokeLinejoin="round" {...props}><path d="M3 9.5C4 17 14 19.5 18.8 12.2L21.5 6.5 17 8.2C8.5 4.4 4 6.2 3 9.5Z" /><circle cx="7.2" cy="9.4" r="1.1" fill="currentColor" stroke="none" /></svg>;
}
