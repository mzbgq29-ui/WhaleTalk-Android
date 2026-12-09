import type { HTMLAttributes, ReactNode } from 'react';
export function LiquidPanel({ accent, className = '', children, ...props }: HTMLAttributes<HTMLElement> & { accent?: boolean; children: ReactNode }) {
  return <section className={`liquid-panel ${accent ? 'accent' : ''} ${className}`} {...props}>{children}</section>;
}
