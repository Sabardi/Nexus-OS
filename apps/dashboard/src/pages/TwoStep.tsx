import { useEffect, useState } from 'react';
import { api } from '../api';
import { useI18n } from '../i18n';
import { Button, CopyText, Dialog, Field, FormDialog } from '../ui';

function QrCode({ rows, label }: { rows: string[]; label: string }) {
  const size = rows.length;
  const path = rows.flatMap((row, y) => [...row].map((cell, x) => (cell === '1' ? `M${x} ${y}h1v1h-1z` : ''))).join('');
  return (
    <svg className="qr" viewBox={`-4 -4 ${size + 8} ${size + 8}`} role="img" aria-label={label} shapeRendering="crispEdges">
      <rect x={-4} y={-4} width={size + 8} height={size + 8} fill="#fff" />
      <path d={path} fill="#000" />
    </svg>
  );
}

export function EnableTwoStep({ onClose }: { onClose: () => void }) {
  const { t, tr } = useI18n();
  const [setup, setSetup] = useState<{ secret: string; qr: string[] } | null>(null);
  const [error, setError] = useState('');
  const [code, setCode] = useState('');
  const [recovery, setRecovery] = useState<string[] | null>(null);
  useEffect(() => {
    api<{ secret: string; qr: string[] }>('POST', '/me/mfa/start').then(setSetup, (caught: Error) => setError(caught.message));
  }, []);
  const title = t('Two-step sign-in', 'Masuk dua langkah');
  if (recovery) {
    return (
      <Dialog title={t('Save your recovery codes', 'Simpan kode pemulihan')} onClose={onClose}>
        <div className="body">
          <p>{t('Two-step sign-in is on. If you lose your phone, each of these codes lets you in once. They are not shown again.', 'Masuk dua langkah sudah aktif. Jika ponsel hilang, tiap kode ini bisa dipakai masuk satu kali. Kode tidak ditampilkan lagi.')}</p>
          <CopyText text={recovery.join('\n')} />
        </div>
        <footer><Button kind="primary" onClick={onClose}>{t('I saved them', 'Sudah saya simpan')}</Button></footer>
      </Dialog>
    );
  }
  if (!setup) return <Dialog title={title} onClose={onClose}><div className="body">{error ? <p className="notice bad">{tr(error)}</p> : <p>{t('Loading…', 'Memuat…')}</p>}</div></Dialog>;
  return (
    <FormDialog title={title} submit={t('Turn on', 'Aktifkan')} onClose={onClose} keepOpen
      onSubmit={async () => setRecovery((await api<{ recovery_codes: string[] }>('POST', '/me/mfa/enable', { code })).recovery_codes)}>
      <p>{t('Scan this with an authenticator app, such as Google Authenticator or Aegis.', 'Pindai ini dengan aplikasi authenticator, misalnya Google Authenticator atau Aegis.')}</p>
      <QrCode rows={setup.qr} label={t('QR code for the authenticator app', 'Kode QR untuk aplikasi authenticator')} />
      <details><summary>{t('Cannot scan?', 'Tidak bisa memindai?')}</summary><p>{t('Type this key into the app:', 'Ketik kunci ini di aplikasi:')} <code className="wrap">{setup.secret}</code></p></details>
      <Field label={t('Code shown in the app', 'Kode yang tampil di aplikasi')}>{(id) => <input id={id} required autoFocus inputMode="numeric" autoComplete="one-time-code" pattern="\d{6}" maxLength={6} value={code} onChange={(e) => setCode(e.target.value)} />}</Field>
    </FormDialog>
  );
}

export function DisableTwoStep({ onClose }: { onClose: () => void }) {
  const { t } = useI18n();
  const [password, setPassword] = useState('');
  return (
    <FormDialog danger title={t('Turn off two-step sign-in?', 'Matikan masuk dua langkah?')} submit={t('Turn off', 'Matikan')} onClose={onClose} onSubmit={() => api('POST', '/me/mfa/disable', { password })}>
      <Field label={t('Current password', 'Kata sandi saat ini')}>{(id) => <input id={id} type="password" required autoFocus autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />}</Field>
    </FormDialog>
  );
}
