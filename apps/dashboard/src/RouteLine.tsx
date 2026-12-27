import { useI18n } from './i18n';
import type { Environment, Profile, Proxy } from './types';

/**
 * The path a profile's traffic takes, drawn as it is: solid while open, cut
 * where NEXUS blocks it.
 */
export function RouteLine({ profile, environment, proxies }: { profile: Profile; environment?: Environment; proxies: Proxy[] }) {
  const { t, tr } = useI18n();
  const proxyId = profile.proxy_id ?? environment?.proxy_id;
  const proxy = proxies.find((p) => p.id === proxyId);
  const running = profile.status.state === 'running';
  if (!proxyId) {
    return <span className={`route direct ${running ? 'on' : ''}`} title={t("Uses this computer's own connection", 'Memakai koneksi komputer ini sendiri')}><i /><b>{t('Direct', 'Langsung')}</b><i /></span>;
  }
  const error = profile.status.gateway?.last_error;
  const proxyDown = proxy?.status === 'stopped' || proxy?.last_check?.ok === false || Boolean(error?.startsWith('proxy '));
  const state = proxyDown ? 'cut' : running ? 'on' : '';
  const title = proxyDown
    ? t('The proxy is not working. Traffic is blocked, never sent directly.', 'Proxy tidak berfungsi. Trafik diblokir, tidak pernah dikirim langsung.')
    : error ? tr(error) : t('All traffic goes through this proxy', 'Semua trafik lewat proxy ini');
  return <span className={`route ${state}`} title={title}><i /><b>{proxy?.name ?? '?'}</b><i /></span>;
}
