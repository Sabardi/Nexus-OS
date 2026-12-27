import { Copy, Download, Pencil, Play, Plus, Square, Trash2, Upload } from 'lucide-react';
import { useState } from 'react';
import { api, useData } from '../api';
import { ago, bytes } from '../format';
import { useI18n } from '../i18n';
import { POLICIES } from '../policy';
import { useSession } from '../session';
import type { Environment, Policy, Proxy } from '../types';
import { Badge, Button, Check, Empty, Field, FormDialog, LoadError, PageHead, useAction } from '../ui';

type Open = { kind: 'edit'; item?: Environment } | { kind: 'clone' | 'delete'; item: Environment } | { kind: 'import' } | null;

export function Environments() {
  const { t, tr, lang } = useI18n();
  const { can } = useSession();
  const { data, error, refresh } = useData<Environment[]>('/environments', 5000);
  const { data: proxies } = useData<Proxy[]>('/proxies', 10_000);
  const { busy, run, toast } = useAction(refresh);
  const [open, setOpen] = useState<Open>(null);
  const manage = can('manage_environments');
  const close = () => { setOpen(null); void refresh(); };

  async function start(item: Environment) {
    const result = await api<{ started: number; errors: string[] }>('POST', `/environments/${item.id}/start`);
    for (const message of result.errors) {
      const [name, ...rest] = message.split(': ');
      toast('bad', `${name}: ${tr(rest.join(': '))}`);
    }
  }
  async function download(item: Environment) {
    const file = await api('GET', `/environments/${item.id}/export`);
    saveFile(`${item.name.replace(/[^\w-]+/g, '-')}.nexus.json`, JSON.stringify(file, null, 2));
  }

  return (
    <>
      <PageHead title={t('Environments', 'Environment')} lead={t('A group of browser profiles that share one route to the internet.', 'Kumpulan profil browser yang memakai satu jalur internet yang sama.')}>
        {manage && <>
          <Button onClick={() => setOpen({ kind: 'import' })}><Upload size={16} />{t('Import', 'Impor')}</Button>
          <Button kind="primary" onClick={() => setOpen({ kind: 'edit' })}><Plus size={16} />{t('New environment', 'Environment baru')}</Button>
        </>}
      </PageHead>
      <LoadError error={error} />
      {data?.length === 0 && (
        <Empty title={t('No environments yet', 'Belum ada environment')}>
          <p>{t('Create one for each separate job, such as a client or a project.', 'Buat satu untuk tiap pekerjaan yang terpisah, misalnya per klien atau per proyek.')}</p>
        </Empty>
      )}
      <div className="cards">
        {data?.map((item) => {
          const policy = POLICIES.find((p) => p.id === item.policy)!;
          const name = (id: string | null) => proxies?.find((p) => p.id === id)?.name ?? '…';
          return (
            <article key={item.id} className="card">
              <header>
                <h2>{item.name}</h2>
                <Badge tone={item.running_count ? 'good' : 'idle'}>{item.running_count ? t(`${item.running_count} running`, `${item.running_count} berjalan`) : t('Stopped', 'Berhenti')}</Badge>
              </header>
              {item.description && <p className="muted">{item.description}</p>}
              <dl>
                <div><dt>{t('Route', 'Jalur')}</dt><dd>{t(policy.en, policy.id_)}{item.proxy_id && <> · {name(item.proxy_id)}</>}{item.failover_proxy_id && <> → {name(item.failover_proxy_id)}</>}</dd></div>
                <div><dt>{t('Profiles', 'Profil')}</dt><dd>{item.profile_count}{item.memory > 0 && <> · {bytes(item.memory)}</>}</dd></div>
                <div><dt>{t('Last used', 'Terakhir dipakai')}</dt><dd>{ago(item.last_used_at, lang)}</dd></div>
              </dl>
              {item.problems.map((problem) => <p key={problem} className="notice warn">{tr(problem)}</p>)}
              <footer>
                {can('run_profiles') && (item.running_count
                  ? <Button disabled={busy.has(item.id)} onClick={() => run(item.id, () => api('POST', `/environments/${item.id}/stop`))}><Square size={15} />{t('Stop all', 'Hentikan semua')}</Button>
                  : <Button kind="primary" disabled={busy.has(item.id) || !item.profile_count} onClick={() => run(item.id, () => start(item))}><Play size={15} />{t('Start all', 'Jalankan semua')}</Button>)}
                {manage && <span className="icons">
                  <Button kind="icon" title={t('Edit', 'Ubah')} aria-label={t('Edit', 'Ubah')} onClick={() => setOpen({ kind: 'edit', item })}><Pencil size={16} /></Button>
                  <Button kind="icon" title={t('Clone', 'Gandakan')} aria-label={t('Clone', 'Gandakan')} onClick={() => setOpen({ kind: 'clone', item })}><Copy size={16} /></Button>
                  <Button kind="icon" title={t('Export', 'Ekspor')} aria-label={t('Export', 'Ekspor')} onClick={() => run(`x${item.id}`, () => download(item))}><Download size={16} /></Button>
                  <Button kind="icon" title={t('Delete', 'Hapus')} aria-label={t('Delete', 'Hapus')} onClick={() => setOpen({ kind: 'delete', item })}><Trash2 size={16} /></Button>
                </span>}
              </footer>
            </article>
          );
        })}
      </div>
      {open?.kind === 'edit' && <EditDialog item={open.item} proxies={proxies ?? []} onClose={close} />}
      {open?.kind === 'import' && <ImportDialog proxies={proxies ?? []} onClose={close} />}
      {open?.kind === 'clone' && <CloneDialog path={`/environments/${open.item.id}`} name={open.item.name} onClose={close} />}
      {open?.kind === 'delete' && <DeleteDialog path={`/environments/${open.item.id}`} name={open.item.name} onClose={close} />}
    </>
  );
}

export function saveFile(name: string, text: string, type = 'application/json') {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const link = Object.assign(document.createElement('a'), { href: url, download: name });
  link.click();
  URL.revokeObjectURL(url);
}

interface Routing { policy: Policy; proxy_id: string; failover_proxy_id: string }

function RoutingFields({ value, onChange, proxies, failover = true }: { value: Routing; onChange: (value: Routing) => void; proxies: Proxy[]; failover?: boolean }) {
  const { t } = useI18n();
  const policies = failover ? POLICIES : POLICIES.filter((p) => p.id !== 'approved_failover');
  const options = proxies.map((p) => <option key={p.id} value={p.id}>{p.name}</option>);
  return (
    <>
      <fieldset className="choices">
        <legend>{t('Route to the internet', 'Jalur ke internet')}</legend>
        {policies.map((policy) => (
          <label key={policy.id}>
            <input type="radio" name="policy" checked={value.policy === policy.id} onChange={() => onChange({ ...value, policy: policy.id, ...(policy.id === 'manual_direct' && { proxy_id: '' }) })} />
            <span>{t(policy.en, policy.id_)}<small>{t(policy.hintEn, policy.hintId)}</small></span>
          </label>
        ))}
      </fieldset>
      {value.policy !== 'manual_direct' && (
        <Field label="Proxy" hint={proxies.length ? undefined : t('Add a proxy on the Proxies page first.', 'Tambahkan proxy dulu di halaman Proxy.')}>
          {(id, hint) => <select id={id} aria-describedby={hint} required value={value.proxy_id} onChange={(e) => onChange({ ...value, proxy_id: e.target.value })}><option value="">{t('Choose a proxy', 'Pilih proxy')}</option>{options}</select>}
        </Field>
      )}
      {value.policy === 'approved_failover' && (
        <Field label={t('Backup proxy', 'Proxy cadangan')}>
          {(id) => <select id={id} required value={value.failover_proxy_id} onChange={(e) => onChange({ ...value, failover_proxy_id: e.target.value })}><option value="">{t('Choose a proxy', 'Pilih proxy')}</option>{options}</select>}
        </Field>
      )}
    </>
  );
}

function EditDialog({ item, proxies, onClose }: { item?: Environment; proxies: Proxy[]; onClose: () => void }) {
  const { t } = useI18n();
  const [name, setName] = useState(item?.name ?? '');
  const [description, setDescription] = useState(item?.description ?? '');
  const [profile, setProfile] = useState(t('Main', 'Utama'));
  const [routing, setRouting] = useState<Routing>({
    policy: item?.policy ?? (proxies.length ? 'proxy_required' : 'manual_direct'),
    proxy_id: item?.proxy_id ?? '', failover_proxy_id: item?.failover_proxy_id ?? '',
  });
  const environment = { name, description, ...routing };
  const save = () => item
    ? api('PUT', `/environments/${item.id}`, environment)
    : api('POST', '/environments', { environment, first_profile: profile.trim() || null });
  return (
    <FormDialog title={item ? t('Edit environment', 'Ubah environment') : t('New environment', 'Environment baru')} submit={item ? t('Save', 'Simpan') : t('Create', 'Buat')} onSubmit={save} onClose={onClose}>
      <Field label={t('Name', 'Nama')}>{(id) => <input id={id} required autoFocus maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />}</Field>
      <Field label={t('Description (optional)', 'Keterangan (opsional)')}>{(id) => <input id={id} maxLength={500} value={description} onChange={(e) => setDescription(e.target.value)} />}</Field>
      <RoutingFields value={routing} onChange={setRouting} proxies={proxies} />
      {!item && <Field label={t('First browser profile', 'Profil browser pertama')} hint={t('Leave empty to add profiles later.', 'Kosongkan untuk menambah profil nanti.')}>{(id, hint) => <input id={id} aria-describedby={hint} maxLength={80} value={profile} onChange={(e) => setProfile(e.target.value)} />}</Field>}
    </FormDialog>
  );
}

function ImportDialog({ proxies, onClose }: { proxies: Proxy[]; onClose: () => void }) {
  const { t } = useI18n();
  const [file, setFile] = useState<File | null>(null);
  const [routing, setRouting] = useState<Routing>({ policy: 'manual_direct', proxy_id: '', failover_proxy_id: '' });
  async function save() {
    let content: unknown;
    try {
      content = JSON.parse(await file!.text());
    } catch {
      throw new Error('this is not a NEXUS environment file');
    }
    await api('POST', '/environments/import', { file: content, policy: routing.policy, proxy_id: routing.proxy_id || null });
  }
  return (
    <FormDialog title={t('Import environment', 'Impor environment')} submit={t('Import', 'Impor')} onSubmit={save} onClose={onClose}>
      <Field label={t('Exported file', 'File hasil ekspor')} hint={t('Contains settings only, no cookies or passwords.', 'Hanya berisi pengaturan, tanpa cookie atau kata sandi.')}>
        {(id, hint) => <input id={id} aria-describedby={hint} type="file" accept=".json" required onChange={(e) => setFile(e.target.files?.[0] ?? null)} />}
      </Field>
      <RoutingFields value={routing} onChange={setRouting} proxies={proxies} failover={false} />
    </FormDialog>
  );
}

/** Used for environments and profiles alike. */
export function CloneDialog({ path, name: original, onClose }: { path: string; name: string; onClose: () => void }) {
  const { t } = useI18n();
  const [name, setName] = useState(`${original} ${t('copy', 'salinan')}`);
  const [copyData, setCopyData] = useState(false);
  return (
    <FormDialog title={t(`Clone ${original}`, `Gandakan ${original}`)} submit={t('Clone', 'Gandakan')} onClose={onClose} onSubmit={() => api('POST', `${path}/clone`, { name, copy_data: copyData })}>
      <Field label={t('Name of the copy', 'Nama salinan')}>{(id) => <input id={id} required autoFocus maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />}</Field>
      <Check checked={copyData} onChange={setCopyData} label={t('Copy browser data as well', 'Salin juga data browser')} hint={t('Cookies, sessions and extensions. Close the browser first.', 'Cookie, sesi, dan ekstensi. Tutup browsernya dulu.')} />
    </FormDialog>
  );
}

export function DeleteDialog({ path, name, onClose }: { path: string; name: string; onClose: () => void }) {
  const { t } = useI18n();
  const [purge, setPurge] = useState(false);
  return (
    <FormDialog danger title={t(`Delete ${name}?`, `Hapus ${name}?`)} submit={t('Delete', 'Hapus')} onClose={onClose} onSubmit={() => api('DELETE', path, { purge })}>
      <p>{purge
        ? t('The browser data is erased and cannot be recovered.', 'Data browser akan dihapus dan tidak bisa dikembalikan.')
        : t('The browser data is moved to the trash folder inside the NEXUS data folder.', 'Data browser dipindahkan ke folder trash di dalam folder data NEXUS.')}</p>
      <Check checked={purge} onChange={setPurge} label={t('Erase the browser data permanently', 'Hapus data browser secara permanen')} />
    </FormDialog>
  );
}
