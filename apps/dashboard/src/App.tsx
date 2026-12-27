import {
  Bell, Boxes, Fingerprint, Gauge, Globe, LogOut, MonitorSmartphone, Network, Radar, ScrollText, Server, Settings as SettingsIcon, ShieldCheck, Users, Workflow,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { api, setSignedOutHandler, useData } from './api';
import { useI18n } from './i18n';
import { SessionContext, useSession } from './session';
import type { Notification, Permission, Status } from './types';
import { Badge, Button, Dialog, LoadError } from './ui';
import { ago } from './format';
import { Activity } from './pages/Activity';
import { Automation } from './pages/Automation';
import { Connection } from './pages/Connection';
import { Dashboard } from './pages/Dashboard';
import { Devices } from './pages/Devices';
import { Environments } from './pages/Environments';
import { FingerprintLab } from './pages/FingerprintLab';
import { NetworkSafety } from './pages/NetworkSafety';
import { Nodes } from './pages/Nodes';
import { Profiles } from './pages/Profiles';
import { Proxies } from './pages/Proxies';
import { Settings } from './pages/Settings';
import { SignIn } from './pages/SignIn';
import { Team } from './pages/Team';

const PAGES = [
  { id: 'dashboard', en: 'Overview', id_: 'Ringkasan', icon: Gauge, view: Dashboard },
  { id: 'profiles', en: 'Browser profiles', id_: 'Profil browser', icon: Globe, view: Profiles },
  { id: 'environments', en: 'Environments', id_: 'Environment', icon: Boxes, view: Environments },
  { id: 'proxies', en: 'Proxies', id_: 'Proxy', icon: Network, view: Proxies },
  { id: 'fingerprint', en: 'Fingerprint Lab', id_: 'Fingerprint Lab', icon: Fingerprint, view: FingerprintLab },
  { id: 'devices', en: 'Devices', id_: 'Perangkat', icon: MonitorSmartphone, view: Devices },
  { id: 'automation', en: 'Automation', id_: 'Automation', icon: Workflow, view: Automation },
  { id: 'nodes', en: 'Nodes', id_: 'Node', icon: Server, view: Nodes },
  { id: 'connection', en: 'IP and connection', id_: 'IP dan koneksi', icon: Radar, view: Connection, needs: 'inspect_network' },
  { id: 'network', en: 'Network safety', id_: 'Keamanan jaringan', icon: ShieldCheck, view: NetworkSafety, needs: 'inspect_network' },
  { id: 'activity', en: 'Logs and audit', id_: 'Log dan audit', icon: ScrollText, view: Activity, needs: 'view_audit' },
  { id: 'team', en: 'Team', id_: 'Tim', icon: Users, view: Team, needs: 'manage_users' },
  { id: 'settings', en: 'Settings', id_: 'Pengaturan', icon: SettingsIcon, view: Settings },
] as const;

function useHashPage() {
  const read = () => location.hash.replace(/^#\/?/, '');
  const [page, setPage] = useState(read);
  useEffect(() => {
    const update = () => setPage(read());
    addEventListener('hashchange', update);
    return () => removeEventListener('hashchange', update);
  }, []);
  return page;
}

export function App() {
  const { data: status, error, refresh } = useData<Status>('/status');
  const [signedOut, setSignedOut] = useState(false);
  const reload = useCallback(async () => {
    await refresh();
    setSignedOut(false);
  }, [refresh]);
  useEffect(() => setSignedOutHandler(() => setSignedOut(true)), []);
  const session = useMemo(() => {
    if (!status?.user || signedOut) return null;
    const permissions = new Set<Permission>(status.permissions);
    return { user: status.user, version: status.version, can: (p: Permission) => permissions.has(p), reload };
  }, [status, signedOut, reload]);
  if (!status) return <main className="gate"><LoadError error={error} /></main>;
  if (!session) return <SignIn setup={status.setup_required} onDone={reload} />;
  return (
    <SessionContext.Provider value={session}>
      <Shell />
    </SessionContext.Provider>
  );
}

export function LanguageSwitch() {
  const { lang, setLang } = useI18n();
  return (
    <div className="lang" role="group" aria-label="Bahasa / Language">
      <button type="button" aria-pressed={lang === 'id'} onClick={() => setLang('id')}>ID</button>
      <button type="button" aria-pressed={lang === 'en'} onClick={() => setLang('en')}>EN</button>
    </div>
  );
}

function Shell() {
  const { t } = useI18n();
  const current = useSession();
  const hash = useHashPage();
  const pages = PAGES.filter((page) => !('needs' in page) || current.can(page.needs));
  const active = pages.find((page) => page.id === hash) ?? pages[0]!;
  const View = active.view;
  return (
    <div className="shell">
      <nav className="side" aria-label={t('Main', 'Utama')}>
        <a className="brand" href="#/dashboard"><img src="/icon.svg" alt="" width={28} height={28} /><span>NEXUS OS</span></a>
        <ul>
          {pages.map((page) => (
            <li key={page.id}>
              <a href={`#/${page.id}`} aria-current={page === active ? 'page' : undefined}>
                <page.icon size={17} aria-hidden /><span>{t(page.en, page.id_)}</span>
              </a>
            </li>
          ))}
        </ul>
        <div className="side-foot">
          <Alerts />
          <LanguageSwitch />
          <div className="who">
            <span><b>{current.user.username}</b><small>v{current.version}</small></span>
            <Button kind="icon" aria-label={t('Sign out', 'Keluar')} title={t('Sign out', 'Keluar')}
              onClick={() => void api('POST', '/logout').finally(current.reload)}><LogOut size={16} /></Button>
          </div>
        </div>
      </nav>
      <main key={active.id}><View /></main>
    </div>
  );
}

function Alerts() {
  const { t, tr, lang } = useI18n();
  const { data, refresh } = useData<Notification[]>('/notifications', 10_000);
  const [open, setOpen] = useState(false);
  const unread = data?.filter((n) => !n.read).length ?? 0;
  function close() {
    setOpen(false);
    // Viewers may read alerts but not clear them for everyone; the refusal is expected.
    if (unread) void api('POST', '/notifications/read').catch(() => {}).then(refresh);
  }
  return (
    <>
      <button type="button" className="alerts" onClick={() => setOpen(true)}>
        <Bell size={17} aria-hidden /><span>{t('Alerts', 'Peringatan')}</span>
        {unread > 0 && <b className="count">{unread}</b>}
      </button>
      {open && (
        <Dialog title={t('Alerts', 'Peringatan')} onClose={close}>
          <div className="body">
            {!data?.length && <p className="muted">{t('Nothing has needed your attention.', 'Belum ada yang perlu diperhatikan.')}</p>}
            <ul className="feed">
              {data?.map((n) => (
                <li key={n.id} className={n.read ? 'read' : ''}>
                  <Badge tone={n.severity === 'critical' ? 'bad' : n.severity === 'warning' ? 'warn' : 'idle'}>
                    {n.severity === 'critical' ? t('Critical', 'Kritis') : n.severity === 'warning' ? t('Warning', 'Peringatan') : t('Info', 'Info')}
                  </Badge>
                  <p>{tr(n.message)}</p>
                  <small>{ago(n.created_at, lang)}</small>
                </li>
              ))}
            </ul>
          </div>
        </Dialog>
      )}
    </>
  );
}
