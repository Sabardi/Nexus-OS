import { AlertTriangle, CheckCircle2, CircleSlash, Clock, X, XCircle } from 'lucide-react';
import {
  createContext, useCallback, useContext, useEffect, useId, useRef, useState,
  type ButtonHTMLAttributes, type FormEvent, type ReactNode,
} from 'react';
import { ApiError } from './api';
import { useI18n } from './i18n';

export type Tone = 'good' | 'warn' | 'bad' | 'idle' | 'busy';

const ICONS = { good: CheckCircle2, warn: AlertTriangle, bad: XCircle, idle: CircleSlash, busy: Clock };

export function Badge({ tone, children }: { tone: Tone; children: ReactNode }) {
  const Icon = ICONS[tone];
  return (
    <span className={`badge ${tone}`}>
      <Icon size={13} aria-hidden />
      {children}
    </span>
  );
}

interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  kind?: 'primary' | 'plain' | 'danger' | 'icon';
}
export function Button({ kind = 'plain', className = '', type = 'button', ...rest }: ButtonProps) {
  return <button type={type} className={`btn ${kind} ${className}`} {...rest} />;
}

export function PageHead({ title, lead, children }: { title: string; lead: string; children?: ReactNode }) {
  return (
    <header className="page-head">
      <div>
        <h1>{title}</h1>
        <p>{lead}</p>
      </div>
      {children && <div className="actions">{children}</div>}
    </header>
  );
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <h2>{title}</h2>
      {children}
    </div>
  );
}

export function LoadError({ error }: { error: ApiError | null }) {
  const { tr } = useI18n();
  return error ? <p className="notice bad" role="alert">{tr(error.message)}</p> : null;
}

export function Field({ label, hint, children }: { label: string; hint?: string; children: (id: string, hintId?: string) => ReactNode }) {
  const id = useId();
  const hintId = hint ? `${id}-hint` : undefined;
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      {children(id, hintId)}
      {hint && <small id={hintId}>{hint}</small>}
    </div>
  );
}

export function Check({ label, hint, checked, onChange }: { label: string; hint?: string; checked: boolean; onChange: (on: boolean) => void }) {
  return (
    <label className="check">
      <input type="checkbox" checked={checked} onChange={(event) => onChange(event.target.checked)} />
      <span>
        {label}
        {hint && <small>{hint}</small>}
      </span>
    </label>
  );
}

/** Text to copy, such as a code or a command. */
export function CopyText({ text }: { text: string }) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
    } catch {
      // Not allowed here; the text can still be selected.
    }
  }
  return (
    <div className="copy">
      <pre tabIndex={0}>{text}</pre>
      <Button onClick={copy}>{copied ? t('Copied', 'Tersalin') : t('Copy', 'Salin')}</Button>
    </div>
  );
}

/** Modal dialog. The native element gives focus trapping and Escape for free. */
export function Dialog({ title, onClose, wide, children }: { title: string; onClose: () => void; wide?: boolean; children: ReactNode }) {
  const { t } = useI18n();
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  useEffect(() => {
    ref.current?.showModal();
  }, []);
  return (
    <dialog ref={ref} className={wide ? 'wide' : ''} aria-labelledby={titleId} onCancel={(event) => { event.preventDefault(); onClose(); }}>
      <header>
        <h2 id={titleId}>{title}</h2>
        <Button kind="icon" aria-label={t('Close', 'Tutup')} onClick={onClose}><X size={18} /></Button>
      </header>
      {children}
    </dialog>
  );
}

/** Dialog with a form. Keeps the dialog open and shows the reason if saving fails. */
export function FormDialog({ title, submit, danger, wide, keepOpen, onSubmit, onClose, children }: {
  title: string; submit: string; danger?: boolean; wide?: boolean;
  /** The caller shows a result instead of closing. */
  keepOpen?: boolean;
  onSubmit: () => Promise<unknown>; onClose: () => void; children: ReactNode;
}) {
  const { t, tr } = useI18n();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  async function handle(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError('');
    try {
      await onSubmit();
      if (!keepOpen) onClose();
    } catch (caught) {
      setError((caught as Error).message);
      setBusy(false);
    }
  }
  return (
    <Dialog title={title} onClose={onClose} wide={wide}>
      <form onSubmit={handle}>
        <div className="body">{children}</div>
        {error && <p className="notice bad" role="alert">{tr(error)}</p>}
        <footer>
          <Button onClick={onClose}>{t('Cancel', 'Batal')}</Button>
          <Button type="submit" kind={danger ? 'danger' : 'primary'} disabled={busy}>{busy ? t('Working…', 'Memproses…') : submit}</Button>
        </footer>
      </form>
    </Dialog>
  );
}

type Toast = { id: number; tone: 'good' | 'bad'; text: string };
const ToastContext = createContext<(tone: Toast['tone'], text: string) => void>(() => {});

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const next = useRef(0);
  const show = useCallback((tone: Toast['tone'], text: string) => {
    const id = next.current++;
    setToasts((all) => [...all.slice(-3), { id, tone, text }]);
    setTimeout(() => setToasts((all) => all.filter((toast) => toast.id !== id)), tone === 'bad' ? 9000 : 4000);
  }, []);
  return (
    <ToastContext.Provider value={show}>
      {children}
      <div className="toasts" role="status">
        {toasts.map((toast) => (
          <p key={toast.id} className={`notice ${toast.tone}`}>{toast.text}</p>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

/**
 * Run actions that belong to a row or button. `busy` holds the key of each
 * action in progress; failures appear as a message.
 */
export function useAction(after?: () => unknown) {
  const { tr } = useI18n();
  const toast = useContext(ToastContext);
  const [busy, setBusy] = useState<ReadonlySet<string>>(new Set());
  const run = useCallback(
    async (key: string, work: () => Promise<unknown>, success?: string) => {
      setBusy((all) => new Set(all).add(key));
      try {
        await work();
        if (success) toast('good', success);
      } catch (caught) {
        toast('bad', tr((caught as Error).message));
      }
      setBusy((all) => {
        const rest = new Set(all);
        rest.delete(key);
        return rest;
      });
      await after?.();
    },
    [after, toast, tr],
  );
  return { busy, run, toast };
}

export function Tabs<T extends string>({ value, onChange, tabs }: { value: T; onChange: (value: T) => void; tabs: [T, string][] }) {
  return (
    <div className="tabs" role="tablist">
      {tabs.map(([id, label]) => (
        <button key={id} type="button" role="tab" aria-selected={id === value} onClick={() => onChange(id)}>{label}</button>
      ))}
    </div>
  );
}
