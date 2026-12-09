export function LiquidSwitch({ checked, onChange, title, description, disabled = false }: { checked: boolean; onChange: (value: boolean) => void; title: string; description?: string; disabled?: boolean }) {
  return <label className={`switch-row ${disabled ? 'disabled' : ''}`}><span><strong>{title}</strong>{description && <small>{description}</small>}</span><input type="checkbox" role="switch" checked={checked} onChange={e => onChange(e.target.checked)} disabled={disabled} /><span className="switch-track" aria-hidden="true"><span /></span></label>;
}
