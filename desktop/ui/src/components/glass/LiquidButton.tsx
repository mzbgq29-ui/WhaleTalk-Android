import { LoaderCircle } from 'lucide-react';
import type { ButtonHTMLAttributes } from 'react';
export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> { loading?: boolean; small?: boolean; danger?: boolean }
export function LiquidButton({ children, className = '', loading, small, danger, disabled, ...props }: ButtonProps) {
  return <button type="button" className={`liquid-button ${small ? 'small' : ''} ${danger ? 'danger' : ''} ${className}`} disabled={disabled || loading} {...props}>{loading && <LoaderCircle className="spin" size={16} />}{children}</button>;
}
