import type { ButtonHTMLAttributes } from 'react';
export function LiquidChoice({ selected, className = '', ...props }: ButtonHTMLAttributes<HTMLButtonElement> & { selected: boolean }) { return <button type="button" aria-pressed={selected} className={`liquid-choice ${selected ? 'selected' : ''} ${className}`} {...props} />; }
