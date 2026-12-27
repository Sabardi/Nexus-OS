import { Archive, Copy, Pencil, Play, Plus, Square, Trash2 } from 'lucide-react';
import { useMemo, useState } from 'react';
import { api, useData } from '../api';
import { ago, bytes, dateTime } from '../format';
import { useI18n } from '../i18n';
import { RouteLine } from '../RouteLine';
import { useSession } from '../session';
import type { Environment, Profile, ProfileSettings, Proxy } from '../types';
import { Badge, Button, Dialog, Empty, Field, FormDialog, LoadError, PageHead, useAction } from '../ui';
import { CloneDialog, DeleteDialog } from './Environments';

type Open = { kind: 'edit'; item?: Profile } | { kind: 'clone' | 'delete' | 'backups'; item: Profile } | null;
type Sort = 'name' | 'recent' | 'environment';

export function Profiles() {
  const { t, lang } = useI18n();
  const { can } = useSession();
  const { data, error, refresh } = useData<Profile[]>('/profiles', 3000);
  const { data: environments } = useData<Environment[]>('/environments', 10_000);
  const { data: proxies } = useData<Proxy[]>('/proxies', 5000);
  const { busy, run } = useAction(refresh);
  const [open, setOpen] = useState<Open>(null);
  const [search, setSearch] = useState('');
  const [environment, setEnvironment] = useState('');
  const [state, setState] = useState('');
  const [sort, setSort] = useState<Sort>('name');
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const manage = can('manage_environments');
  const names = useMemo(() => new Map(environments?.map((e) => [e.id, e])), [environments]);
  const close = () => { setOpen(null); void refresh(); };

  const shown = (data ?? [])
    .filter((p) => !environment || p.environment_id === environment)
    .filter((p) => !state || (p.status.state === 'stopped') === (state === 'stopped'))
    .filter((p) => `${p.name} ${p.notes} ${names.get(p.environment_id)?.name}`.toLowerCase().includes(search.toLowerCase()))
    .sort((a, b) => {
      if (sort === 'recent') return (b.last_used_at ?? '').localeCompare(a.last_used_at ?? '');
      const by = (p: Profile) => (sort === 'environment' ? `${names.get(p.environment_id)?.name} ` : '') + p.name;
      return by(a).localeCompare(by(b), lang, { numeric: true });
    });
  // A filter must not leave hidden profiles in the selection.
  const chosen = shown.filter((p) => selected.has(p.id));
  const act = (profile: Profile, action: 'start' | 'stop') => run(profile.id, () => api('POST', `/profiles/${profile.id}/${action}`));
  async function bulk(action: 'start' | 'stop') {
    const wanted = action === 'start' ? 'stopped' : 'running';
    const targets = chosen.filter((p) => p.status.state === wanted);
    const question = action === 'start' ? t(`Open ${targets.length} browsers?`, `Buka ${targets.length} browser?`) : t(`Close ${targets.length} browsers?`, `Tutup ${targets.length} browser?`);
    setConfirm({ question, go: async () => { for (const profile of targets) await act(profile, action); setSelected(new Set()); } });
  }
  const [confirm, setConfirm] = useState<{ question: string; go: () => Promise<void> } | null>(null);
  function toggle(id: string) {
    const next = new Set(selected);
    if (!next.delete(id)) next.add(id);
    setSelected(next);
  }

  return (
    <>
      <PageHead title={t('Browser profiles', 'Profil browser')} lead={t('Each profile is a separate browser with its own logins, cookies and route.', 'Tiap profil adalah browser terpisah dengan login, cookie, dan jalurnya sendiri.')}>
        {manage && <Button kind="primary" disabled={!environments?.length} onClick={() => setOpen({ kind: 'edit' })}><Plus size={16} />{t('New profile', 'Profil baru')}</Button>}
      </PageHead>
      <LoadError error={error} />
      {data?.length === 0 ? (
        <Empty title={t('No profiles yet', 'Belum ada profil')}>
          <p>{environments?.length
            ? t('Add the first profile to one of your environments.', 'Tambahkan profil pertama ke salah satu environment.')
            : <>{t('Start by creating an environment.', 'Mulai dengan membuat environment.')} <a href="#/environments">{t('Go to environments', 'Buka environment')}</a></>}</p>
        </Empty>
      ) : (
        <>
          <div className="filters">
            <input type="search" placeholder={t('Search profiles', 'Cari profil')} aria-label={t('Search profiles', 'Cari profil')} value={search} onChange={(e) => setSearch(e.target.value)} />
            <select aria-label="Environment" value={environment} onChange={(e) => setEnvironment(e.target.value)}>
              <option value="">{t('All environments', 'Semua environment')}</option>
              {environments?.map((e) => <option key={e.id} value={e.id}>{e.name}</option>)}
            </select>
            <select aria-label="Status" value={state} onChange={(e) => setState(e.target.value)}>
              <option value="">{t('Any status', 'Semua status')}</option>
              <option value="running">{t('Running', 'Berjalan')}</option>
              <option value="stopped">{t('Stopped', 'Berhenti')}</option>
            </select>
            <select aria-label={t('Sort', 'Urutkan')} value={sort} onChange={(e) => setSort(e.target.value as Sort)}>
              <option value="name">{t('By name', 'Menurut nama')}</option>
              <option value="recent">{t('Recently used', 'Terakhir dipakai')}</option>
              <option value="environment">{t('By environment', 'Menurut environment')}</option>
            </select>
            {chosen.length > 0 && can('run_profiles') && <span className="bulk">
              {t(`${chosen.length} selected`, `${chosen.length} dipilih`)}
              <Button onClick={() => bulk('start')}><Play size={15} />{t('Start', 'Jalankan')}</Button>
              <Button onClick={() => bulk('stop')}><Square size={15} />{t('Stop', 'Hentikan')}</Button>
            </span>}
          </div>
          <div className="table-wrap">
            <table>
              <thead><tr>
                <th className="tick"><input type="checkbox" aria-label={t('Select all', 'Pilih semua')} checked={shown.length > 0 && chosen.length === shown.length} onChange={(e) => setSelected(new Set(e.target.checked ? shown.map((p) => p.id) : []))} /></th>
                <th>{t('Profile', 'Profil')}</th><th>Status</th><th>{t('Route', 'Jalur')}</th><th>{t('Last used', 'Terakhir dipakai')}</th><th><span className="sr">{t('Actions', 'Tindakan')}</span></th>
              </tr></thead>
              <tbody>
                {shown.map((profile) => {
                  const running = profile.status.state === 'running';
                  const stopped = profile.status.state === 'stopped';
                  return (
                    <tr key={profile.id}>
                      <td className="tick"><input type="checkbox" aria-label={profile.name} checked={selected.has(profile.id)} onChange={() => toggle(profile.id)} /></td>
                      <td><b>{profile.name}</b><small>{names.get(profile.environment_id)?.name}</small></td>
                      <td>
                        <Badge tone={running ? 'good' : stopped ? 'idle' : 'busy'}>{running ? (profile.status.automated ? t('Automated', 'Otomatis') : t('Running', 'Berjalan')) : stopped ? t('Stopped', 'Berhenti') : t('Busy', 'Sibuk')}</Badge>
                        {running && <small>{profile.status.browser}{profile.memory ? ` · ${bytes(profile.memory)}` : ''}</small>}
                      </td>
                      <td><RouteLine profile={profile} environment={names.get(profile.environment_id)} proxies={proxies ?? []} /></td>
                      <td>{ago(profile.last_used_at, lang)}</td>
                      <td className="row-actions">
                        {can('run_profiles') && (running
                          ? <Button disabled={busy.has(profile.id)} onClick={() => act(profile, 'stop')}><Square size={15} />{t('Stop', 'Hentikan')}</Button>
                          : <Button kind="primary" disabled={!stopped || busy.has(profile.id)} onClick={() => act(profile, 'start')}><Play size={15} />{busy.has(profile.id) ? t('Opening…', 'Membuka…') : t('Start', 'Jalankan')}</Button>)}
                        {manage && <span className="icons">
                          <Button kind="icon" title={t('Edit', 'Ubah')} aria-label={t(`Edit ${profile.name}`, `Ubah ${profile.name}`)} onClick={() => setOpen({ kind: 'edit', item: profile })}><Pencil size={16} /></Button>
                          <Button kind="icon" title={t('Clone', 'Gandakan')} aria-label={t(`Clone ${profile.name}`, `Gandakan ${profile.name}`)} onClick={() => setOpen({ kind: 'clone', item: profile })}><Copy size={16} /></Button>
                          <Button kind="icon" title={t('Backups', 'Cadangan')} aria-label={t(`Backups of ${profile.name}`, `Cadangan ${profile.name}`)} onClick={() => setOpen({ kind: 'backups', item: profile })}><Archive size={16} /></Button>
                          <Button kind="icon" title={t('Delete', 'Hapus')} aria-label={t(`Delete ${profile.name}`, `Hapus ${profile.name}`)} onClick={() => setOpen({ kind: 'delete', item: profile })}><Trash2 size={16} /></Button>
                        </span>}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
            {data && shown.length === 0 && <p className="muted pad">{t('No profile matches these filters.', 'Tidak ada profil yang cocok dengan filter ini.')}</p>}
          </div>
        </>
      )}
      {confirm && <FormDialog title={confirm.question} submit={t('Continue', 'Lanjutkan')} onClose={() => setConfirm(null)} onSubmit={async () => void confirm.go()}><p>{t('This runs one after another.', 'Dijalankan satu per satu.')}</p></FormDialog>}
      {open?.kind === 'edit' && <EditDialog item={open.item} environments={environments ?? []} proxies={proxies ?? []} preset={environment} onClose={close} />}
      {open?.kind === 'clone' && <CloneDialog path={`/profiles/${open.item.id}`} name={open.item.name} onClose={close} />}
      {open?.kind === 'delete' && <DeleteDialog path={`/profiles/${open.item.id}`} name={open.item.name} onClose={close} />}
      {open?.kind === 'backups' && <Backups profile={open.item} onClose={close} />}
    </>
  );
}

const DEFAULTS: ProfileSettings = {
  browser: 'auto', start_url: '', language: '', timezone: '', user_agent: '', window_width: 1280, window_height: 800, webrtc: 'proxy_only',
};

function EditDialog({ item, environments, proxies, preset, onClose }: { item?: Profile; environments: Environment[]; proxies: Proxy[]; preset: string; onClose: () => void }) {
  const { t } = useI18n();
  const [form, setForm] = useState({
    environment_id: item?.environment_id ?? (preset || environments[0]?.id || ''), name: item?.name ?? '', proxy_id: item?.proxy_id ?? '', notes: item?.notes ?? '',
  });
  const [settings, setSettings] = useState<ProfileSettings>(item?.settings ?? DEFAULTS);
  const set = <K extends keyof ProfileSettings>(key: K, value: ProfileSettings[K]) => setSettings((all) => ({ ...all, [key]: value }));
  const save = () => api(item ? 'PUT' : 'POST', item ? `/profiles/${item.id}` : '/profiles', { ...form, settings });
  return (
    <FormDialog wide title={item ? t('Edit profile', 'Ubah profil') : t('New profile', 'Profil baru')} submit={item ? t('Save', 'Simpan') : t('Create', 'Buat')} onSubmit={save} onClose={onClose}>
      <div className="cols">
        <Field label={t('Name', 'Nama')}>{(id) => <input id={id} required autoFocus maxLength={80} value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} />}</Field>
        <Field label="Environment">{(id) => <select id={id} value={form.environment_id} onChange={(e) => setForm({ ...form, environment_id: e.target.value })}>{environments.map((e) => <option key={e.id} value={e.id}>{e.name}</option>)}</select>}</Field>
        <Field label="Browser">{(id) => <select id={id} value={settings.browser} onChange={(e) => set('browser', e.target.value as ProfileSettings['browser'])}>
          <option value="auto">{t('First one found', 'Yang pertama ditemukan')}</option>
          {['chrome', 'edge', 'chromium', 'brave'].map((b) => <option key={b} value={b}>{b[0]!.toUpperCase() + b.slice(1)}</option>)}
          <option value="firefox">{t('Firefox (experimental)', 'Firefox (eksperimental)')}</option>
        </select>}</Field>
        <Field label="Proxy">{(id) => <select id={id} value={form.proxy_id} onChange={(e) => setForm({ ...form, proxy_id: e.target.value })}><option value="">{t('Same as the environment', 'Sama dengan environment')}</option>{proxies.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}</select>}</Field>
        <Field label={t('Start page (optional)', 'Halaman awal (opsional)')}>{(id) => <input id={id} type="url" placeholder="https://" value={settings.start_url} onChange={(e) => set('start_url', e.target.value)} />}</Field>
        <Field label={t('Language', 'Bahasa')} hint={t('For example id-ID. Empty keeps the browser default.', 'Contoh id-ID. Kosong berarti bawaan browser.')}>{(id, hint) => <input id={id} aria-describedby={hint} value={settings.language} onChange={(e) => set('language', e.target.value)} />}</Field>
        <Field label={t('Time zone', 'Zona waktu')} hint={t('For example Asia/Makassar. On Windows it applies to automation only.', 'Contoh Asia/Makassar. Di Windows hanya berlaku untuk automation.')}>{(id, hint) => <input id={id} aria-describedby={hint} list="zones" value={settings.timezone} onChange={(e) => set('timezone', e.target.value)} />}</Field>
        <datalist id="zones">{Intl.supportedValuesOf('timeZone').map((zone) => <option key={zone} value={zone} />)}</datalist>
        <Field label={t('Window size', 'Ukuran jendela')}>{(id) => <span className="pair">
          <input id={id} type="number" min={400} max={7680} required aria-label={t('Width', 'Lebar')} value={settings.window_width} onChange={(e) => set('window_width', e.target.valueAsNumber || 0)} />×
          <input type="number" min={300} max={4320} required aria-label={t('Height', 'Tinggi')} value={settings.window_height} onChange={(e) => set('window_height', e.target.valueAsNumber || 0)} />
        </span>}</Field>
        <Field label="WebRTC">{(id) => <select id={id} value={settings.webrtc} onChange={(e) => set('webrtc', e.target.value as ProfileSettings['webrtc'])}>
          <option value="proxy_only">{t("Hide this computer's address", 'Sembunyikan alamat komputer ini')}</option>
          <option value="default">{t('Browser default', 'Bawaan browser')}</option>
        </select>}</Field>
        <Field label={t('User agent (optional)', 'User agent (opsional)')} hint={t('Changes the text only. Websites can still tell the real browser.', 'Hanya mengubah teks. Situs tetap bisa mengenali browser aslinya.')}>{(id, hint) => <input id={id} aria-describedby={hint} maxLength={512} value={settings.user_agent} onChange={(e) => set('user_agent', e.target.value)} />}</Field>
      </div>
      <Field label={t('Notes', 'Catatan')}>{(id) => <textarea id={id} rows={2} maxLength={2000} value={form.notes} onChange={(e) => setForm({ ...form, notes: e.target.value })} />}</Field>
    </FormDialog>
  );
}

function Backups({ profile, onClose }: { profile: Profile; onClose: () => void }) {
  const { t, lang } = useI18n();
  const path = `/profiles/${profile.id}`;
  const { data, error, refresh } = useData<{ file: string; size: number }[]>(`${path}/backups`);
  const { busy, run } = useAction(refresh);
  const [restoring, setRestoring] = useState<string | null>(null);
  const when = (file: string) => {
    const [, y, mo, d, h, mi, s] = /^(\d{4})(\d\d)(\d\d)-(\d\d)(\d\d)(\d\d)/.exec(file) ?? [];
    return y ? dateTime(`${y}-${mo}-${d}T${h}:${mi}:${s}Z`, lang) : file;
  };
  return (
    <Dialog title={t(`Backups of ${profile.name}`, `Cadangan ${profile.name}`)} onClose={onClose}>
      <div className="body">
        <p className="muted">{t('Backups are encrypted and can only be restored with the master key of this NEXUS.', 'Cadangan dienkripsi dan hanya bisa dipulihkan dengan master key NEXUS ini.')}</p>
        <LoadError error={error} />
        <ul className="feed">
          {data?.map((backup) => (
            <li key={backup.file}><p>{when(backup.file)}</p><small>{bytes(backup.size)}</small>
              {restoring === backup.file
                ? <Button kind="danger" disabled={busy.size > 0} onClick={() => run('restore', () => api('POST', `${path}/restore`, { file: backup.file }).then(() => setRestoring(null)), t('Profile restored', 'Profil dipulihkan'))}>{t('Replace current data', 'Ganti data saat ini')}</Button>
                : <Button onClick={() => setRestoring(backup.file)}>{t('Restore', 'Pulihkan')}</Button>}
            </li>
          ))}
        </ul>
        {data?.length === 0 && <p>{t('No backups yet.', 'Belum ada cadangan.')}</p>}
      </div>
      <footer><Button kind="primary" disabled={busy.size > 0} onClick={() => run('backup', () => api('POST', `${path}/backups`), t('Backup created', 'Cadangan dibuat'))}><Archive size={16} />{t('Back up now', 'Cadangkan sekarang')}</Button></footer>
    </Dialog>
  );
}
