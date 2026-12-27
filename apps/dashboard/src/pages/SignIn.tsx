import { useState, type FormEvent } from 'react';
import { LanguageSwitch } from '../App';
import { api, type ApiError } from '../api';
import { useI18n } from '../i18n';
import { Button, Field } from '../ui';

export function SignIn({ setup, onDone }: { setup: boolean; onDone: () => Promise<void> }) {
  const { t, tr } = useI18n();
  // The first-start link carries the setup code after the #, which stays in the browser.
  const [token, setToken] = useState(() => /#setup=(\w+)/.exec(location.hash)?.[1] ?? '');
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [code, setCode] = useState('');
  const [secondStep, setSecondStep] = useState(false);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError('');
    try {
      await api('POST', setup ? '/setup' : '/login', setup ? { token, username, password } : { username, password, code: secondStep ? code : null });
      if (setup) history.replaceState(null, '', '#/dashboard');
      await onDone();
    } catch (caught) {
      const first = (caught as ApiError).code === 'mfa_required' && !secondStep;
      if (first) setSecondStep(true);
      else setError((caught as Error).message);
      setBusy(false);
    }
  }
  return (
    <main className="gate">
      <form onSubmit={submit}>
        <div className="gate-head">
          <img src="/icon.svg" alt="" width={40} height={40} />
          <LanguageSwitch />
        </div>
        <h1>{setup ? t('Create the owner account', 'Buat akun pemilik') : t('Sign in to NEXUS OS', 'Masuk ke NEXUS OS')}</h1>
        {setup && (
          <>
            <p className="muted">{t('This account controls everything. It is stored only on this computer.', 'Akun ini mengendalikan semuanya dan hanya disimpan di komputer ini.')}</p>
            <Field label={t('Setup code', 'Kode penyiapan')} hint={t('Shown in the NEXUS window at first start.', 'Tampil di jendela NEXUS saat pertama kali dijalankan.')}>
              {(id, hint) => <input id={id} aria-describedby={hint} required autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} />}
            </Field>
          </>
        )}
        <Field label={t('Username', 'Nama pengguna')}>
          {(id) => <input id={id} required autoFocus autoComplete="username" value={username} onChange={(e) => setUsername(e.target.value)} />}
        </Field>
        <Field label={t('Password', 'Kata sandi')} hint={setup ? t('At least 10 characters.', 'Minimal 10 karakter.') : undefined}>
          {(id, hint) => <input id={id} aria-describedby={hint} type="password" required minLength={setup ? 10 : undefined} autoComplete={setup ? 'new-password' : 'current-password'} value={password} onChange={(e) => setPassword(e.target.value)} />}
        </Field>
        {secondStep && <Field label={t('Code from your authenticator app', 'Kode dari aplikasi authenticator')} hint={t('Or one of your recovery codes.', 'Atau salah satu kode pemulihan.')}>
          {(id, hint) => <input id={id} aria-describedby={hint} required autoFocus autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value)} />}
        </Field>}
        {error && <p className="notice bad" role="alert">{tr(error)}</p>}
        <Button type="submit" kind="primary" disabled={busy}>{setup ? t('Create account', 'Buat akun') : t('Sign in', 'Masuk')}</Button>
      </form>
    </main>
  );
}
