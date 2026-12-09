import { LiquidButton, type ButtonProps } from './LiquidButton';
export function LiquidOutlinedButton(props: ButtonProps) { return <LiquidButton {...props} className={`outlined ${props.className ?? ''}`} />; }
