import { Copy, Download, ListChecks, Pencil, Plus, Trash2, Upload } from 'lucide-react';
import { useState } from 'react';
import { api, useData } from '../api';
import { Checks } from '../Checks';
import { useI18n } from '../i18n';
import { useSession } from '../session';
import type { CheckResult, Device, DeviceConfig, Devices as All, Profile } from '../types';
import { Button, Check, Dialog, Empty, Field, FormDialog, LoadError, PageHead, useAction } from '../ui';
import { saveFile } from './Environments';

type Draft = { id?: string; name: string; config: DeviceConfig };
type Open = { kind: 'edit'; draft: Draft } | { kind: 'delete'; item: Device } | { kind: 'check'; name: string; checks: CheckResult[] } | { kind: 'import' } | null;

export function Devices() {
  const { t, lang } = useI18n();
  const { can } = useSession();
  const { data, error, refresh } = useData<All>('/devices');
  const { data: profiles } = useData<Profile[]>('/profiles');
  const [open, setOpen] = useState<Open>(null);
  const { busy, run } = useAction();
  const manage = can('manage_environments');
  const close = () => { setOpen(null); void refresh(); };
  const kinds = useKinds();
  const yes = (on: boolean) => (on ? t('Yes', 'Ya') : t('No', 'Tidak'));
  const template = data?.templates[0]?.device;
  const copyName = (name: string) => `${name} ${lang === 'id' ? 'salinan' : 'copy'}`.slice(0, 80);
  return (
    <>
      <PageHead title={t('Devices', 'Perangkat')} lead={t('Test how websites look and behave on other screens, like the device mode of browser developer tools.', 'Uji tampilan dan perilaku situs di layar lain, seperti mode perangkat di alat pengembang browser.')}>
        {manage && <>
          <Button onClick={() => setOpen({ kind: 'import' })}><Upload size={16} />{t('Import', 'Impor')}</Button>
          <Button kind="primary" disabled={!template} onClick={() => template && setOpen({ kind: 'edit', draft: { name: '', config: template } })}><Plus size={16} />{t('New device', 'Perangkat baru')}</Button>
        </>}
      </PageHead>
      <LoadError error={error} />
      <div className="split">
        <section className="panel">
          <h2>{t('Emulated during a device test', 'Diemulasi saat uji perangkat')}</h2>
          <p>{t('Screen size, pixel ratio, touch input, user agent text, language and time zone.', 'Ukuran layar, rasio piksel, sentuhan, teks user agent, bahasa, dan zona waktu.')}</p>
        </section>
        <section className="panel">
          <h2>{t('Always real', 'Selalu asli')}</h2>
          <p>{t('Processor, memory, graphics card, canvas, audio, fonts and IP address. Websites can also see that the browser is being controlled by a test.', 'Prosesor, memori, kartu grafis, canvas, audio, font, dan alamat IP. Situs juga bisa melihat bahwa browser sedang dikendalikan oleh pengujian.')}</p>
        </section>
      </div>
      {data?.devices.length === 0 ? (
        <Empty title={t('No devices yet', 'Belum ada perangkat')}><p>{t('Create one from a template, then choose it in a browser profile.', 'Buat dari templat, lalu pilih di profil browser.')}</p></Empty>
      ) : (
        <div className="table-wrap"><table>
          <thead><tr><th>{t('Name', 'Nama')}</th><th>{t('Screen', 'Layar')}</th><th>{t('Pixel ratio', 'Rasio piksel')}</th><th>{t('Touch', 'Sentuhan')}</th><th>User agent</th><th>{t('Used by', 'Dipakai oleh')}</th><th><span className="sr">{t('Actions', 'Tindakan')}</span></th></tr></thead>
          <tbody>{data?.devices.map((item) => (
            <tr key={item.id}>
              <td><b>{item.name}</b><small>{kinds[item.config.category]}{item.config.notes && ` · ${item.config.notes}`}</small></td>
              <td>{item.config.width}×{item.config.height}</td><td>{item.config.pixel_ratio}</td><td>{yes(item.config.touch)}</td>
              <td>{item.config.user_agent ? t('Emulated', 'Emulasi') : t('Real', 'Asli')}{(item.config.language || item.config.timezone) && <small>{item.config.language} {item.config.timezone}</small>}</td>
              <td>{profiles?.filter((p) => p.device_id === item.id).map((p) => p.name).join(', ') || '–'}</td>
              <td className="row-actions">
                <Button disabled={busy.has(item.id)} onClick={() => run(item.id, async () => setOpen({ kind: 'check', name: item.name, checks: await api('POST', '/devices/check', item.config) }))}><ListChecks size={15} />{t('Check', 'Periksa')}</Button>
                <span className="icons">
                  <Button kind="icon" title={t('Export', 'Ekspor')} aria-label={t(`Export ${item.name}`, `Ekspor ${item.name}`)} onClick={() => saveFile(`${item.name.replace(/[^\w-]+/g, '-')}.device.json`, JSON.stringify({ name: item.name, config: item.config }, null, 2))}><Download size={16} /></Button>
                  {manage && <>
                    <Button kind="icon" title={t('Edit', 'Ubah')} aria-label={t(`Edit ${item.name}`, `Ubah ${item.name}`)} onClick={() => setOpen({ kind: 'edit', draft: item })}><Pencil size={16} /></Button>
                    <Button kind="icon" title={t('Clone', 'Gandakan')} aria-label={t(`Clone ${item.name}`, `Gandakan ${item.name}`)} onClick={() => setOpen({ kind: 'edit', draft: { name: copyName(item.name), config: item.config } })}><Copy size={16} /></Button>
                    <Button kind="icon" title={t('Delete', 'Hapus')} aria-label={t(`Delete ${item.name}`, `Hapus ${item.name}`)} onClick={() => setOpen({ kind: 'delete', item })}><Trash2 size={16} /></Button>
                  </>}
                </span>
              </td>
            </tr>
          ))}</tbody>
        </table></div>
      )}
      {open?.kind === 'edit' && data && <EditDialog draft={open.draft} templates={data.templates} onClose={close} />}
      {open?.kind === 'import' && <ImportDialog onClose={close} />}
      {open?.kind === 'check' && <Dialog title={open.name} onClose={close}><div className="body"><Checks items={open.checks} /></div></Dialog>}
      {open?.kind === 'delete' && <FormDialog danger title={t(`Delete ${open.item.name}?`, `Hapus ${open.item.name}?`)} submit={t('Delete', 'Hapus')} onClose={close} onSubmit={() => api('DELETE', `/devices/${open.item.id}`)}><p>{t('Profiles that use it keep working without device settings.', 'Profil yang memakainya tetap berfungsi tanpa pengaturan perangkat.')}</p></FormDialog>}
    </>
  );
}

function useKinds(): Record<DeviceConfig['category'], string> {
  const { t } = useI18n();
  return { desktop: 'Desktop', laptop: 'Laptop', tablet: 'Tablet', mobile: t('Phone', 'Ponsel') };
}

function EditDialog({ draft, templates, onClose }: { draft: Draft; templates: All['templates']; onClose: () => void }) {
  const { t } = useI18n();
  const kinds = useKinds();
  const [name, setName] = useState(draft.name);
  const [config, setConfig] = useState(draft.config);
  const set = (change: Partial<DeviceConfig>) => setConfig((all) => ({ ...all, ...change }));
  const save = () => (draft.id ? api('PUT', `/devices/${draft.id}`, { name, config }) : api('POST', '/devices', { name, config }));
  return (
    <FormDialog wide title={draft.id ? t('Edit device', 'Ubah perangkat') : t('New device', 'Perangkat baru')} submit={t('Save', 'Simpan')} onSubmit={save} onClose={onClose}>
      <div className="cols">
        <Field label={t('Name', 'Nama')}>{(id) => <input id={id} required autoFocus maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />}</Field>
        <Field label={t('Type of device', 'Jenis perangkat')} hint={t('Fills in the values of a template.', 'Mengisi nilai dari templat.')}>{(id, hint) => (
          <select id={id} aria-describedby={hint} value={config.category} onChange={(e) => set(templates.find((item) => item.id === e.target.value)!.device)}>
            {templates.map((item) => <option key={item.id} value={item.id}>{kinds[item.device.category]}</option>)}
          </select>
        )}</Field>
        <Field label={t('Screen in CSS pixels', 'Layar dalam piksel CSS')}>{(id) => <span className="pair">
          <input id={id} type="number" min={200} max={7680} required aria-label={t('Width', 'Lebar')} value={config.width} onChange={(e) => set({ width: e.target.valueAsNumber || 0 })} />×
          <input type="number" min={200} max={7680} required aria-label={t('Height', 'Tinggi')} value={config.height} onChange={(e) => set({ height: e.target.valueAsNumber || 0 })} />
        </span>}</Field>
        <Field label={t('Pixel ratio', 'Rasio piksel')}>{(id) => <input id={id} type="number" min={0.5} max={5} step="any" required value={config.pixel_ratio} onChange={(e) => set({ pixel_ratio: e.target.valueAsNumber || 0 })} />}</Field>
        <Field label={t('Language (optional)', 'Bahasa (opsional)')}>{(id) => <input id={id} placeholder="id-ID" value={config.language} onChange={(e) => set({ language: e.target.value })} />}</Field>
        <Field label={t('Time zone (optional)', 'Zona waktu (opsional)')}>{(id) => <input id={id} placeholder="Asia/Makassar" value={config.timezone} onChange={(e) => set({ timezone: e.target.value })} />}</Field>
      </div>
      <Check checked={config.touch} onChange={(touch) => set({ touch })} label={t('Touch input', 'Layar sentuh')} />
      <Field label={t('User agent (optional)', 'User agent (opsional)')} hint={t('Empty keeps the real one. {version} becomes the version of your browser.', 'Kosong berarti yang asli. {version} diganti dengan versi browser Anda.')}>{(id, hint) => <textarea id={id} aria-describedby={hint} rows={2} maxLength={512} value={config.user_agent} onChange={(e) => set({ user_agent: e.target.value })} />}</Field>
      <Field label={t('Notes', 'Catatan')}>{(id) => <input id={id} maxLength={500} value={config.notes} onChange={(e) => set({ notes: e.target.value })} />}</Field>
    </FormDialog>
  );
}

function ImportDialog({ onClose }: { onClose: () => void }) {
  const { t } = useI18n();
  const [file, setFile] = useState<File | null>(null);
  async function save() {
    let content: Draft;
    try {
      content = JSON.parse(await file!.text());
    } catch {
      throw new Error(t('This file cannot be read', 'File ini tidak bisa dibaca'));
    }
    await api('POST', '/devices', { name: content.name, config: content.config });
  }
  return (
    <FormDialog title={t('Import device', 'Impor perangkat')} submit={t('Import', 'Impor')} onSubmit={save} onClose={onClose}>
      <Field label={t('Exported file', 'File hasil ekspor')}>{(id) => <input id={id} type="file" accept=".json" required onChange={(e) => setFile(e.target.files?.[0] ?? null)} />}</Field>
    </FormDialog>
  );
}
