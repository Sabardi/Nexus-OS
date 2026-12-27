import { FlaskConical, KeyRound, Pencil, Play, Plus, Server, Share2, Square, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { api, useData } from '../api';
import { ago, bytes } from '../format';
import { useI18n } from '../i18n';
import { useSession } from '../session';
import type { EgressReport, IpRecord, Proxy } from '../types';
import { Badge, Button, Check, Empty, Field, FormDialog, LoadError, PageHead, Tabs, useAction, type Tone } from '../ui';
import { CodeDialog, ConnectDialog, ShareDialog } from './ServerConnection';

export function Proxies() {
  const { t } = useI18n();
  const [tab, setTab] = useState<'proxies' | 'ips'>('proxies');
  return (
    <>
      <PageHead title="Proxy" lead={t('Only servers and addresses that belong to you. NEXUS never uses public proxies.', 'Hanya server dan alamat milik Anda. NEXUS tidak pernah memakai proxy publik.')} />
      <Tabs value={tab} onChange={setTab} tabs={[['proxies', t('Proxies', 'Proxy')], ['ips', t('IP inventory', 'Inventaris IP')]]} />
      {tab === 'proxies' ? <ProxyList /> : <IpList />}
    </>
  );
}

type Open<T> = { kind: 'edit'; item?: T } | { kind: 'start' | 'stop' | 'delete'; item: T } | null;

function ProxyList() {
  const { t, tr, lang } = useI18n();
  const { can } = useSession();
  const { data, error, refresh } = useData<Proxy[]>('/proxies', 3000);
  const { busy, run, toast } = useAction(refresh);
  const [open, setOpen] = useState<Open<Proxy>>(null);
  const [server, setServer] = useState<'connect' | 'share' | Proxy | null>(null);
  const close = () => { setOpen(null); setServer(null); void refresh(); };
  const manage = can('manage_proxies');
  async function verify(proxy: Proxy) {
    const report = await api<EgressReport>('POST', `/proxies/${proxy.id}/verify`);
    if (report.ok) toast('good', t(`${proxy.name} works. Websites see ${report.egress_ip}.`, `${proxy.name} berfungsi. Situs melihat ${report.egress_ip}.`));
    else toast('bad', `${proxy.name}: ${report.problems.map(tr).join('. ')}`);
  }
  return (
    <section>
      <div className="section-head">
        <p className="muted">{t('Several proxies on one server with one public IP still leave through that same IP.', 'Beberapa proxy di satu server dengan satu IP publik tetap keluar lewat IP yang sama.')}</p>
        {manage && <div className="actions">
          <Button kind="primary" onClick={() => setServer('connect')}><Server size={16} />{t('Use my server', 'Pakai server saya')}</Button>
          <Button onClick={() => setServer('share')}><Share2 size={16} />{t('Share this connection', 'Bagikan koneksi ini')}</Button>
          <Button onClick={() => setOpen({ kind: 'edit' })}><Plus size={16} />{t('New proxy', 'Proxy baru')}</Button>
        </div>}
      </div>
      <LoadError error={error} />
      {data?.length === 0 ? (
        <Empty title={t('No proxies yet', 'Belum ada proxy')}>
          <p>{t('You do not need to rent one. Let browsers here use the connection of a server you already have, or run NEXUS on that server and choose a direct connection.', 'Tidak perlu menyewa. Browser di sini bisa memakai koneksi server yang sudah Anda punya, atau jalankan NEXUS di server itu dan pilih koneksi langsung.')}</p>
        </Empty>
      ) : (
        <div className="table-wrap">
          <table>
            <thead><tr><th>Proxy</th><th>Status</th><th>{t('Address seen by websites', 'Alamat yang dilihat situs')}</th><th>{t('Traffic', 'Trafik')}</th><th><span className="sr">{t('Actions', 'Tindakan')}</span></th></tr></thead>
            <tbody>
              {data?.map((proxy) => {
                const [tone, label]: [Tone, string] = proxy.status === 'running' ? ['good', t('Running', 'Berjalan')] : proxy.status === 'stopped' ? ['idle', t('Stopped', 'Berhenti')] : ['idle', t('Your server', 'Server Anda')];
                const check = proxy.last_check;
                return (
                  <tr key={proxy.id}>
                    <td><b>{proxy.name}</b><small><code>{proxy.protocol}://{proxy.host}:{proxy.port}</code></small></td>
                    <td><Badge tone={tone}>{label}</Badge>{proxy.has_password && <small>{proxy.tls_fingerprint ? t('Encrypted, with password', 'Terenkripsi, pakai kata sandi') : t('Password set', 'Pakai kata sandi')}</small>}</td>
                    <td>{check
                      ? <><Badge tone={check.ok ? 'good' : 'bad'}>{check.egress_ip ?? t('No connection', 'Tidak terhubung')}</Badge>
                          <small>{ago(check.checked_at, lang)}{check.latency_ms !== null && ` · ${check.latency_ms} ms`}</small>
                          {check.same_as_direct && <small>{t("Same as this computer's own IP", 'Sama dengan IP komputer ini')}</small>}
                          {check.problems.map((p) => <small key={p} className="bad-text">{tr(p)}</small>)}</>
                      : <span className="muted">{t('Not tested', 'Belum diuji')}</span>}</td>
                    <td>{proxy.stats
                      ? <>{bytes(proxy.stats.bytes_down + proxy.stats.bytes_up)}<small>{t(`${proxy.stats.active} open, ${proxy.stats.failed} failed`, `${proxy.stats.active} terbuka, ${proxy.stats.failed} gagal`)}</small></>
                      : <span className="muted">–</span>}</td>
                    <td className="row-actions">
                      {can('run_proxies') && <>
                        {proxy.kind === 'local' && (proxy.status === 'running'
                          ? <Button onClick={() => setOpen({ kind: 'stop', item: proxy })}><Square size={15} />{t('Stop', 'Hentikan')}</Button>
                          : <Button kind="primary" onClick={() => setOpen({ kind: 'start', item: proxy })}><Play size={15} />{t('Start', 'Jalankan')}</Button>)}
                        <Button disabled={busy.has(proxy.id) || proxy.status === 'stopped'} onClick={() => run(proxy.id, () => verify(proxy))}><FlaskConical size={15} />{busy.has(proxy.id) ? t('Testing…', 'Menguji…') : t('Test', 'Uji')}</Button>
                      </>}
                      {manage && <span className="icons">
                        {proxy.kind === 'local' && proxy.tls_fingerprint && <Button kind="icon" title={t('Show code', 'Tampilkan kode')} aria-label={t(`Code of ${proxy.name}`, `Kode ${proxy.name}`)} onClick={() => setServer(proxy)}><KeyRound size={16} /></Button>}
                        <Button kind="icon" disabled={proxy.status === 'running'} title={proxy.status === 'running' ? t('Stop it first', 'Hentikan dulu') : t('Edit', 'Ubah')} aria-label={t(`Edit ${proxy.name}`, `Ubah ${proxy.name}`)} onClick={() => setOpen({ kind: 'edit', item: proxy })}><Pencil size={16} /></Button>
                        <Button kind="icon" disabled={proxy.status === 'running'} title={proxy.status === 'running' ? t('Stop it first', 'Hentikan dulu') : t('Delete', 'Hapus')} aria-label={t(`Delete ${proxy.name}`, `Hapus ${proxy.name}`)} onClick={() => setOpen({ kind: 'delete', item: proxy })}><Trash2 size={16} /></Button>
                      </span>}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {server === 'connect' && <ConnectDialog onClose={close} />}
      {server === 'share' && <ShareDialog onShared={(proxy) => { setServer(proxy); void refresh(); }} onClose={close} />}
      {server !== null && typeof server === 'object' && <CodeDialog proxy={server} onClose={close} />}
      {open?.kind === 'edit' && <ProxyDialog item={open.item} onClose={close} />}
      {open?.kind === 'start' && (
        <FormDialog title={t(`Start ${open.item.name}?`, `Jalankan ${open.item.name}?`)} submit={t('Start', 'Jalankan')} onClose={close} onSubmit={() => api('POST', `/proxies/${open.item.id}/start`, { approve: true })}>
          <p>{t('NEXUS opens this port on your computer:', 'NEXUS membuka port ini di komputer Anda:')} <code>{open.item.host}:{open.item.port}</code></p>
          <p className="muted">{t('Routes, DNS, firewall and RDP stay as they are. NEXUS compares them before and after and warns you about any difference. To undo, stop the proxy.', 'Route, DNS, firewall, dan RDP tidak diubah. NEXUS membandingkannya sebelum dan sesudah, lalu memberi tahu jika ada perbedaan. Untuk membatalkan, hentikan proxy.')}</p>
        </FormDialog>
      )}
      {open?.kind === 'stop' && (
        <FormDialog danger title={t(`Stop ${open.item.name}?`, `Hentikan ${open.item.name}?`)} submit={t('Stop', 'Hentikan')} onClose={close} onSubmit={() => api('POST', `/proxies/${open.item.id}/stop`, { approve: true })}>
          <p>{t('Browsers that use it lose their connection at once. They do not switch to a direct connection.', 'Browser yang memakainya langsung kehilangan koneksi. Browser tidak akan beralih ke koneksi langsung.')}</p>
        </FormDialog>
      )}
      {open?.kind === 'delete' && (
        <FormDialog danger title={t(`Delete ${open.item.name}?`, `Hapus ${open.item.name}?`)} submit={t('Delete', 'Hapus')} onClose={close} onSubmit={() => api('DELETE', `/proxies/${open.item.id}`)}>
          <p>{t('Its settings and stored password are removed.', 'Pengaturan dan kata sandinya akan dihapus.')}</p>
        </FormDialog>
      )}
    </section>
  );
}

function ProxyDialog({ item, onClose }: { item?: Proxy; onClose: () => void }) {
  const { t } = useI18n();
  const { data: ips } = useData<IpRecord[]>('/ips');
  const [form, setForm] = useState({
    name: item?.name ?? '', kind: item?.kind ?? 'local', protocol: item?.protocol ?? 'http', host: item?.host ?? '127.0.0.1',
    port: item?.port ?? 8118, username: item?.username ?? '', egress_ip: item?.egress_ip ?? '', max_connections: item?.max_connections ?? 256,
    connect_timeout_s: item?.connect_timeout_s ?? 15, idle_timeout_s: item?.idle_timeout_s ?? 300,
    allow_private_destinations: item?.allow_private_destinations ?? false, autostart: item?.autostart ?? false,
    provider: item?.provider ?? '', ownership_confirmed: item?.kind === 'remote',
  });
  const [password, setPassword] = useState('');
  const set = (change: Partial<typeof form>) => setForm((all) => ({ ...all, ...change }));
  const local = form.kind === 'local';
  const save = () => api(item ? 'PUT' : 'POST', item ? `/proxies/${item.id}` : '/proxies', { proxy: form, ...(password && { password }) });
  const numeric = (label: string, key: 'max_connections' | 'connect_timeout_s' | 'idle_timeout_s', min: number, max: number) => (
    <Field label={label}>{(id) => <input id={id} type="number" required min={min} max={max} value={form[key]} onChange={(e) => set({ [key]: e.target.valueAsNumber || 0 })} />}</Field>
  );
  return (
    <FormDialog wide title={item ? t('Edit proxy', 'Ubah proxy') : t('New proxy', 'Proxy baru')} submit={item ? t('Save', 'Simpan') : t('Create', 'Buat')} onSubmit={save} onClose={onClose}>
      {!item && (
        <fieldset className="choices side-by-side">
          <legend>{t('Where does it run?', 'Berjalan di mana?')}</legend>
          <label><input type="radio" name="kind" checked={local} onChange={() => set({ kind: 'local', host: '127.0.0.1' })} /><span>{t('This computer', 'Komputer ini')}<small>{t('NEXUS runs the proxy itself.', 'NEXUS menjalankan proxynya sendiri.')}</small></span></label>
          <label><input type="radio" name="kind" checked={!local} onChange={() => set({ kind: 'remote', host: '', autostart: false })} /><span>{t('My own server', 'Server milik saya')}<small>{t('A proxy already running on your VPS.', 'Proxy yang sudah berjalan di VPS Anda.')}</small></span></label>
        </fieldset>
      )}
      <div className="cols">
        <Field label={t('Name', 'Nama')}>{(id) => <input id={id} required maxLength={80} value={form.name} onChange={(e) => set({ name: e.target.value })} />}</Field>
        <Field label={t('Protocol', 'Protokol')}>{(id) => <select id={id} value={form.protocol} onChange={(e) => set({ protocol: e.target.value as Proxy['protocol'] })}><option value="http">HTTP / HTTPS CONNECT</option><option value="socks5">SOCKS5</option></select>}</Field>
        {local
          ? <Field label={t('Who may connect', 'Siapa yang boleh terhubung')}>{(id) => <select id={id} value={form.host} onChange={(e) => set({ host: e.target.value })}>
              <option value="127.0.0.1">{t('Only this computer', 'Hanya komputer ini')}</option>
              <option value="0.0.0.0">{t('Other computers too (password required)', 'Komputer lain juga (wajib kata sandi)')}</option>
              {!['127.0.0.1', '0.0.0.0'].includes(form.host) && <option value={form.host}>{form.host}</option>}
            </select>}</Field>
          : <Field label={t('Host or IP address', 'Host atau alamat IP')}>{(id) => <input id={id} required value={form.host} onChange={(e) => set({ host: e.target.value })} />}</Field>}
        <Field label="Port">{(id) => <input id={id} type="number" min={1} max={65535} required value={form.port} onChange={(e) => set({ port: e.target.valueAsNumber || 0 })} />}</Field>
        <Field label={t('Username', 'Nama pengguna')} hint={t('Leave empty for no password.', 'Kosongkan jika tanpa kata sandi.')}>{(id, hint) => <input id={id} aria-describedby={hint} autoComplete="off" value={form.username} onChange={(e) => set({ username: e.target.value })} />}</Field>
        <Field label={t('Password', 'Kata sandi')} hint={item?.has_password ? t('Leave empty to keep the current one.', 'Kosongkan untuk memakai yang sekarang.') : t('Stored encrypted.', 'Disimpan terenkripsi.')}>{(id, hint) => <input id={id} aria-describedby={hint} type="password" autoComplete="new-password" maxLength={255} value={password} onChange={(e) => setPassword(e.target.value)} />}</Field>
        <Field label={local ? t('Leave through this IP', 'Keluar lewat IP ini') : t('Expected IP address', 'Alamat IP yang diharapkan')} hint={local ? t('Must be an address of this computer. Empty means automatic.', 'Harus alamat milik komputer ini. Kosong berarti otomatis.') : t('The test compares this with what websites see.', 'Pengujian membandingkannya dengan yang dilihat situs.')}>
          {(id, hint) => <><input id={id} aria-describedby={hint} list="ips" value={form.egress_ip} onChange={(e) => set({ egress_ip: e.target.value })} /><datalist id="ips">{ips?.filter((ip) => ip.allocation_status === 'active').map((ip) => <option key={ip.id} value={ip.address}>{ip.provider}</option>)}</datalist></>}
        </Field>
        <Field label={local ? t('Provider (optional)', 'Penyedia (opsional)') : t('Provider', 'Penyedia')}>{(id) => <input id={id} required={!local} maxLength={120} value={form.provider} onChange={(e) => set({ provider: e.target.value })} />}</Field>
      </div>
      {!local && <Check checked={form.ownership_confirmed} onChange={(on) => set({ ownership_confirmed: on })} label={t('This server and its IP address are mine or lawfully assigned to me', 'Server ini dan alamat IP-nya milik saya atau dialokasikan secara sah untuk saya')} />}
      {local && <>
        <Check checked={form.autostart} onChange={(on) => set({ autostart: on })} label={t('Start together with NEXUS', 'Jalankan otomatis bersama NEXUS')} hint={t('This counts as your approval for every start.', 'Ini dianggap persetujuan Anda untuk setiap kali dijalankan.')} />
        <details>
          <summary>{t('Limits and access', 'Batas dan akses')}</summary>
          <div className="cols">
            {numeric(t('Connections at once', 'Koneksi bersamaan'), 'max_connections', 1, 10000)}
            {numeric(t('Connect timeout (seconds)', 'Batas waktu sambung (detik)'), 'connect_timeout_s', 1, 300)}
            {numeric(t('Idle timeout (seconds)', 'Batas waktu diam (detik)'), 'idle_timeout_s', 5, 86400)}
          </div>
          <Check checked={form.allow_private_destinations} onChange={(on) => set({ allow_private_destinations: on })} label={t('Allow access to local network addresses', 'Izinkan akses ke alamat jaringan lokal')} hint={t('Off protects RDP, SSH and other local services from proxy users.', 'Jika mati, RDP, SSH, dan layanan lokal lain terlindungi dari pengguna proxy.')} />
        </details>
      </>}
    </FormDialog>
  );
}

function IpList() {
  const { t, tr, lang } = useI18n();
  const { can } = useSession();
  const { data, error, refresh } = useData<IpRecord[]>('/ips');
  const { busy, run } = useAction(refresh);
  const [open, setOpen] = useState<Open<IpRecord>>(null);
  const close = () => { setOpen(null); void refresh(); };
  const manage = can('manage_proxies');
  const health: Record<IpRecord['health'], [Tone, string]> = {
    unchecked: ['idle', t('Not checked', 'Belum diperiksa')], verified: ['good', t('Verified', 'Terverifikasi')],
    mismatch: ['warn', t('Different outside', 'Berbeda di luar')], failed: ['bad', t('Failed', 'Gagal')],
  };
  const allocation = { active: t('Active', 'Aktif'), pending: t('Pending', 'Menunggu'), released: t('Released', 'Dilepas') };
  return (
    <section>
      <div className="section-head">
        <p className="muted">{t('Addresses that your providers assigned to you. NEXUS records them but never assigns them to an adapter.', 'Alamat yang dialokasikan penyedia untuk Anda. NEXUS hanya mencatat, tidak pernah memasangnya ke adaptor.')}</p>
        {manage && <Button kind="primary" onClick={() => setOpen({ kind: 'edit' })}><Plus size={16} />{t('Add address', 'Tambah alamat')}</Button>}
      </div>
      <LoadError error={error} />
      {data?.length === 0 ? <Empty title={t('No addresses recorded', 'Belum ada alamat tercatat')} /> : (
        <div className="table-wrap"><table>
          <thead><tr><th>{t('Address', 'Alamat')}</th><th>{t('Provider', 'Penyedia')}</th><th>{t('Allocation', 'Alokasi')}</th><th>{t('Check', 'Pemeriksaan')}</th><th><span className="sr">{t('Actions', 'Tindakan')}</span></th></tr></thead>
          <tbody>{data?.map((ip) => (
            <tr key={ip.id}>
              <td><code>{ip.address}</code><small>{ip.ip_type}</small></td>
              <td>{ip.provider}<small>{[ip.server, ip.interface].filter(Boolean).join(' · ')}</small></td>
              <td>{allocation[ip.allocation_status]}</td>
              <td><Badge tone={health[ip.health][0]}>{health[ip.health][1]}</Badge>{ip.health_detail && <small>{tr(ip.health_detail)}</small>}{ip.last_checked_at && <small>{ago(ip.last_checked_at, lang)}</small>}</td>
              <td className="row-actions">
                {can('run_proxies') && <Button disabled={busy.has(ip.id)} onClick={() => run(ip.id, () => api('POST', `/ips/${ip.id}/verify`))}><FlaskConical size={15} />{t('Check', 'Periksa')}</Button>}
                {manage && <span className="icons">
                  <Button kind="icon" aria-label={t(`Edit ${ip.address}`, `Ubah ${ip.address}`)} title={t('Edit', 'Ubah')} onClick={() => setOpen({ kind: 'edit', item: ip })}><Pencil size={16} /></Button>
                  <Button kind="icon" aria-label={t(`Delete ${ip.address}`, `Hapus ${ip.address}`)} title={t('Delete', 'Hapus')} onClick={() => setOpen({ kind: 'delete', item: ip })}><Trash2 size={16} /></Button>
                </span>}
              </td>
            </tr>
          ))}</tbody>
        </table></div>
      )}
      {open?.kind === 'edit' && <IpDialog item={open.item} onClose={close} />}
      {open?.kind === 'delete' && <FormDialog danger title={t(`Delete ${open.item.address}?`, `Hapus ${open.item.address}?`)} submit={t('Delete', 'Hapus')} onClose={close} onSubmit={() => api('DELETE', `/ips/${open.item.id}`)}><p>{t('Only the record is removed. The address itself does not change.', 'Hanya catatannya yang dihapus. Alamatnya sendiri tidak berubah.')}</p></FormDialog>}
    </section>
  );
}

function IpDialog({ item, onClose }: { item?: IpRecord; onClose: () => void }) {
  const { t } = useI18n();
  const [form, setForm] = useState({
    address: item?.address ?? '', provider: item?.provider ?? '', server: item?.server ?? '', interface: item?.interface ?? '',
    allocation_status: item?.allocation_status ?? 'active', notes: item?.notes ?? '',
  });
  const text = (label: string, key: 'address' | 'provider' | 'server' | 'interface' | 'notes', required = false) => (
    <Field label={label}>{(id) => <input id={id} required={required} value={form[key]} onChange={(e) => setForm({ ...form, [key]: e.target.value })} />}</Field>
  );
  return (
    <FormDialog title={item ? t('Edit address', 'Ubah alamat') : t('Add address', 'Tambah alamat')} submit={t('Save', 'Simpan')} onClose={onClose} onSubmit={() => api(item ? 'PUT' : 'POST', item ? `/ips/${item.id}` : '/ips', form)}>
      {text(t('IP address', 'Alamat IP'), 'address', true)}
      {text(t('Provider', 'Penyedia'), 'provider', true)}
      {text(t('Server (optional)', 'Server (opsional)'), 'server')}
      {text(t('Adapter (optional)', 'Adaptor (opsional)'), 'interface')}
      <Field label={t('Allocation', 'Alokasi')}>{(id) => <select id={id} value={form.allocation_status} onChange={(e) => setForm({ ...form, allocation_status: e.target.value as IpRecord['allocation_status'] })}><option value="active">{t('Active', 'Aktif')}</option><option value="pending">{t('Pending', 'Menunggu')}</option><option value="released">{t('Released', 'Dilepas')}</option></select>}</Field>
      {text(t('Notes (optional)', 'Catatan (opsional)'), 'notes')}
    </FormDialog>
  );
}
