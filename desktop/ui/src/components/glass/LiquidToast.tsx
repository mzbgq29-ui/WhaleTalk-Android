import { useEffect } from 'react';
import { CheckCircle2, Info, CircleAlert, X } from 'lucide-react';
import { useApp, type Toast } from '../../state/AppContext';
function ToastItem({ toast }: { toast: Toast }) {
  const { dismiss } = useApp();
  useEffect(() => { const timer = setTimeout(() => dismiss(toast.id), toast.tone === 'error' ? 9000 : 4500); return () => clearTimeout(timer); }, [toast, dismiss]);
  const Icon = toast.tone === 'success' ? CheckCircle2 : toast.tone === 'error' ? CircleAlert : Info;
  return <div className={`liquid-toast ${toast.tone}`} role={toast.tone === 'error' ? 'alert' : 'status'}><Icon size={18} /><span>{toast.message}</span><button aria-label="关闭通知" onClick={() => dismiss(toast.id)}><X size={15} /></button></div>;
}
export function LiquidToast() { const { toasts } = useApp(); return <div className="toast-stack" aria-live="polite">{toasts.map(t => <ToastItem key={t.id} toast={t} />)}</div>; }
