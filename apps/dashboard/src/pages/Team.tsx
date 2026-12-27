import { KeyRound, Pencil, Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { api, useData } from '../api';
import { ago } from '../format';
import { useI18n } from '../i18n';
import { useSession } from '../session';
import type { Role, User } from '../types';
import { Badge, Button, Check, Field, FormDialog, LoadError, PageHead } from '../ui';

function useRoles(): { id: Role; name: string; hint: string }[] {
  const { t } = useI18n();
  return [
    { id: 'viewer', name: t('Viewer', 'Pengamat'), hint: t('Sees everything except logs and network details.', 'Melihat semuanya kecuali log dan detail jaringan.') },
    { id: 'operator', name: t('Operator', 'Operator'), hint: t('Also starts and stops browsers, proxies and workflows.', 'Juga menjalankan dan menghentikan browser, proxy, dan workflow.') },
    { id: 'administrator', name: t('Administrator', 'Administrator'), hint: t('Also creates, changes and deletes. Reads the logs.', 'Juga membuat, mengubah, dan menghapus. Bisa membaca log.') },
    { id: 'owner', name: t('Owner', 'Pemilik'), hint: t('Also manages the team.', 'Juga mengelola tim.') },
  ];
}

export function Team() {
  const { t, lang } = useI18n();
  const { user: me } = useSession();
  const roles = useRoles();
  const { data, error, refresh } = useData<User[]>('/users');
  const [open, setOpen] = useState<{ kind: 'edit'; item?: User } | { kind: 'delete' | 'password'; item: User } | null>(null);
  const close = () => { setOpen(null); void refresh(); };
  return (
    <>
      <PageHead title={t('Team', 'Tim')} lead={t('People who may use this NEXUS, and what each of them can do.', 'Siapa saja yang boleh memakai NEXUS ini, dan apa yang bisa mereka lakukan.')}>
        <Button kind="primary" onClick={() => setOpen({ kind: 'edit' })}><Plus size={16} />{t('Add person', 'Tambah orang')}</Button>
      </PageHead>
      <LoadError error={error} />
      <div className="table-wrap"><table>
        <thead><tr><th>{t('Name', 'Nama')}</th><th>{t('Role', 'Peran')}</th><th>{t('Last sign-in', 'Terakhir masuk')}</th><th><span className="sr">{t('Actions', 'Tindakan')}</span></th></tr></thead>
        <tbody>{data?.map((user) => (
          <tr key={user.id}>
            <td><b>{user.username}</b>{user.id === me.id && <small>{t('You', 'Anda')}</small>}</td>
            <td>{roles.find((r) => r.id === user.role)?.name} {user.disabled && <Badge tone="idle">{t('Disabled', 'Nonaktif')}</Badge>}</td>
            <td>{ago(user.last_login_at, lang)}</td>
            <td className="row-actions"><span className="icons">
              <Button kind="icon" title={t('Edit', 'Ubah')} aria-label={t(`Edit ${user.username}`, `Ubah ${user.username}`)} onClick={() => setOpen({ kind: 'edit', item: user })}><Pencil size={16} /></Button>
              {user.id !== me.id && <>
                <Button kind="icon" title={t('Set new password', 'Ganti kata sandi')} aria-label={t(`Set a new password for ${user.username}`, `Ganti kata sandi ${user.username}`)} onClick={() => setOpen({ kind: 'password', item: user })}><KeyRound size={16} /></Button>
                <Button kind="icon" title={t('Delete', 'Hapus')} aria-label={t(`Delete ${user.username}`, `Hapus ${user.username}`)} onClick={() => setOpen({ kind: 'delete', item: user })}><Trash2 size={16} /></Button>
              </>}
            </span></td>
          </tr>
        ))}</tbody>
      </table></div>
      {open?.kind === 'edit' && <UserDialog item={open.item} onClose={close} />}
      {open?.kind === 'password' && <PasswordDialog user={open.item} onClose={close} />}
      {open?.kind === 'delete' && <FormDialog danger title={t(`Delete ${open.item.username}?`, `Hapus ${open.item.username}?`)} submit={t('Delete', 'Hapus')} onClose={close} onSubmit={() => api('DELETE', `/users/${open.item.id}`)}><p>{t('This person is signed out at once. Their audit entries stay.', 'Orang ini langsung dikeluarkan. Catatan auditnya tetap ada.')}</p></FormDialog>}
    </>
  );
}

function UserDialog({ item, onClose }: { item?: User; onClose: () => void }) {
  const { t } = useI18n();
  const roles = useRoles();
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [role, setRole] = useState<Role>(item?.role ?? 'operator');
  const [disabled, setDisabled] = useState(item?.disabled ?? false);
  return (
    <FormDialog title={item ? item.username : t('Add person', 'Tambah orang')} submit={t('Save', 'Simpan')} onClose={onClose}
      onSubmit={() => item ? api('PUT', `/users/${item.id}`, { role, disabled }) : api('POST', '/users', { username, password, role })}>
      {!item && <>
        <Field label={t('Username', 'Nama pengguna')}>{(id) => <input id={id} required autoFocus autoComplete="off" value={username} onChange={(e) => setUsername(e.target.value)} />}</Field>
        <Field label={t('Password', 'Kata sandi')} hint={t('At least 10 characters.', 'Minimal 10 karakter.')}>{(id, hint) => <input id={id} aria-describedby={hint} type="password" required minLength={10} autoComplete="new-password" value={password} onChange={(e) => setPassword(e.target.value)} />}</Field>
      </>}
      <fieldset className="choices"><legend>{t('Role', 'Peran')}</legend>
        {roles.map((r) => <label key={r.id}><input type="radio" name="role" checked={role === r.id} onChange={() => setRole(r.id)} /><span>{r.name}<small>{r.hint}</small></span></label>)}
      </fieldset>
      {item && <Check checked={disabled} onChange={setDisabled} label={t('Disable this account', 'Nonaktifkan akun ini')} />}
    </FormDialog>
  );
}

function PasswordDialog({ user, onClose }: { user: User; onClose: () => void }) {
  const { t } = useI18n();
  const [password, setPassword] = useState('');
  return (
    <FormDialog title={t(`New password for ${user.username}`, `Kata sandi baru untuk ${user.username}`)} submit={t('Save', 'Simpan')} onClose={onClose} onSubmit={() => api('POST', `/users/${user.id}/password`, { password })}>
      <Field label={t('Password', 'Kata sandi')} hint={t('At least 10 characters. The person is signed out everywhere.', 'Minimal 10 karakter. Orang ini dikeluarkan dari semua perangkat.')}>{(id, hint) => <input id={id} aria-describedby={hint} type="password" required minLength={10} autoFocus autoComplete="new-password" value={password} onChange={(e) => setPassword(e.target.value)} />}</Field>
    </FormDialog>
  );
}
