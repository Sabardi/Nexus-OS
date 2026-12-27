export type Role = 'owner' | 'administrator' | 'operator' | 'viewer';
export type Permission =
  | 'view' | 'run_profiles' | 'run_proxies' | 'run_automation' | 'inspect_network'
  | 'manage_environments' | 'manage_proxies' | 'manage_automation' | 'manage_nodes'
  | 'manage_settings' | 'view_audit' | 'manage_users';

export interface User {
  id: string; username: string; role: Role; disabled: boolean; created_at: string; last_login_at: string | null;
  mfa_enabled: boolean; restricted: boolean; environments: string[];
}
export interface Status {
  app: string; version: string; setup_required: boolean; user: User | null; permissions: Permission[] | null;
}

export type Policy = 'proxy_required' | 'fail_closed' | 'manual_direct' | 'approved_failover';
export interface Environment {
  id: string; name: string; description: string; policy: Policy; proxy_id: string | null;
  failover_proxy_id: string | null; created_at: string; last_used_at: string | null;
  profile_count: number; running_count: number; memory: number; problems: string[];
}

export interface GatewayStats {
  active: number; total: number; failed: number; rejected: number;
  bytes_up: number; bytes_down: number; last_error: string | null;
}
export interface ProfileSettings {
  browser: 'auto' | 'chrome' | 'chromium' | 'edge' | 'brave' | 'firefox';
  start_url: string; language: string; timezone: string; user_agent: string;
  window_width: number; window_height: number; webrtc: 'proxy_only' | 'default';
}
export interface Profile {
  id: string; environment_id: string; name: string; proxy_id: string | null; settings: ProfileSettings;
  notes: string; tags: string[]; device_id: string | null; created_at: string; last_used_at: string | null; memory: number | null;
  status: { state: string; pid: number | null; browser: string | null; automated: boolean; device: string | null; started_at: string | null; gateway: GatewayStats | null };
}

export interface EgressReport {
  ok: boolean; checked_at: string; latency_ms: number | null; egress_ip: string | null; expected_ip: string | null;
  matches_expected: boolean | null; auth_enforced: boolean | null; same_as_direct: boolean | null; problems: string[];
}
export interface Proxy {
  id: string; name: string; kind: 'local' | 'remote'; engine: string; protocol: 'http' | 'socks5'; host: string; port: number;
  username: string | null; has_password: boolean; egress_ip: string | null; max_connections: number;
  connect_timeout_s: number; idle_timeout_s: number; allow_private_destinations: boolean; autostart: boolean;
  tls_fingerprint: string | null; provider: string; last_check: EgressReport | null; status: 'running' | 'stopped' | 'external'; stats: GatewayStats | null;
}
export interface IpRecord {
  id: string; address: string; ip_type: string; provider: string; server: string; interface: string;
  allocation_status: 'active' | 'pending' | 'released'; notes: string; egress_ip: string | null;
  health: 'unchecked' | 'verified' | 'mismatch' | 'failed'; health_detail: string; last_checked_at: string | null;
}

export interface Capability { id: string; status: 'supported' | 'planned' | 'unsupported'; detail: string }
export interface Metrics {
  cpu_percent: number; memory_used: number; memory_total: number; disk_used: number; disk_total: number;
  network_down: number; network_up: number; processes: number; uptime_s: number;
}
export interface Sample extends Metrics { at: string }
export interface Node {
  id: string; name: string; os: string; agent_version: string; capabilities: Capability[]; metrics: Metrics | null;
  online: boolean; created_at: string; last_heartbeat_at: string | null;
}
export interface NodeCommand {
  id: string; action: string; target: string | null; status: string; result: unknown; created_by: string; created_at: string;
}

export interface Membership { controller: string | null; remote_control: boolean; problem: string | null }
export interface Inventory {
  profiles: { id: string; name: string; environment: string | null; status: { state: string } }[];
  proxies: { id: string; name: string; status: Proxy['status'] }[];
}

export type Step =
  | { action: 'goto'; url: string }
  | { action: 'wait'; ms: number }
  | { action: 'wait_for' | 'click'; selector: string }
  | { action: 'type'; selector: string; text: string }
  | { action: 'expect_text'; text: string }
  | { action: 'extract'; selector: string; name: string }
  | { action: 'screenshot'; name: string };
export interface Task {
  id: string; name: string; profile_id: string; steps: Step[]; headless: boolean; timeout_s: number;
  retry_limit: number; interval_minutes: number | null; enabled: boolean; next_run_at: string | null;
}
export interface Run {
  id: string; task_id: string; task_name: string; trigger: 'manual' | 'schedule'; status: string; attempt: number;
  log: { at: string; message: string }[]; result: Record<string, string | { screenshot: string }>;
  error: string | null; created_at: string; finished_at: string | null; paused: boolean;
}

export type Section<T> = { status: 'available'; value: T } | { status: 'unavailable'; value: string };
export interface NetworkReport {
  os: string; taken_at: string; adapters: { name: string; mac: string; addresses: string[] }[];
  gateways: Section<string[]>; routes: Section<string[]>; dns: Section<string[]>; rdp_firewall: Section<string[]>;
  remote_desktop: Section<{ port: number; listening: boolean; sessions: string[] }>;
  connections: Section<{ established: number; listening: number }>; protected_ports: number[];
}
export interface Operation {
  id: string; title: string; risk: 'low' | 'medium' | 'high' | 'critical';
  policy: 'allowed' | 'requires_approval' | 'prohibited'; rollback: string;
}
export interface BaselineCheck {
  saved: string | null; checked?: string; changes?: { setting: string; before: string | null; after: string | null }[];
  unchecked?: string[];
}

export type Outcome = 'pass' | 'warning' | 'fail' | 'unknown';
export interface CheckResult { id: string; outcome: Outcome; detail: string; found: string; evidence: string[]; recommendation: string | null }
export type PropertyStatus = 'supported' | 'unsupported' | 'restricted' | 'unavailable' | 'not_tested';
export type PropertyCategory = 'navigator' | 'screen' | 'graphics' | 'audio' | 'fonts' | 'storage' | 'api';
export interface Property {
  id: string; category: PropertyCategory; status: PropertyStatus; value: unknown; method: string;
  limitation: string | null; at: string; emulated: boolean;
}
export interface InspectionSummary { id: string; profile_id: string | null; title: string; score: number | null; created_at: string }
export interface Inspection extends InspectionSummary {
  report: {
    properties: Property[]; consistency: { score: number | null; checks: CheckResult[] };
    computer: Record<string, string | number | null>; device: string | null; headless: boolean;
  };
}
export interface Difference {
  id: string; category: PropertyCategory; relation: 'same' | 'different' | 'unsupported' | 'unknown'; first: unknown; second: unknown;
}
export interface DeviceConfig {
  category: 'desktop' | 'laptop' | 'tablet' | 'mobile'; width: number; height: number; pixel_ratio: number; touch: boolean;
  user_agent: string; language: string; timezone: string; notes: string;
}
export interface Device { id: string; name: string; config: DeviceConfig; created_at: string }
export interface Devices { devices: Device[]; templates: { id: string; device: DeviceConfig }[] }
export interface IpAnswer { address: string | null; error: string | null }
export interface EgressAddresses { proxy: string | null; endpoint: string | null; v4: IpAnswer; v6: IpAnswer; checked_at: string }
export interface IpMetadata {
  source: string; limitation: string; checked_at: string; error: string | null; country: string | null; region: string | null; city: string | null;
  asn: number | null; organisation: string | null; network: string | null; allocation: string | null;
}
export type NetworkInspection = { id: string; title: string; created_at: string } & (
  { kind: 'ip'; report: EgressAddresses } | { kind: 'diagnostics'; report: CheckResult[] }
);

export interface AuditEntry {
  seq: number; at: string; actor: string; action: string; target: string; outcome: 'success' | 'denied' | 'failure'; detail: string;
}
export interface LogLine { at: string; severity: string; module: string; message: string }
export interface Notification {
  id: string; severity: 'info' | 'warning' | 'critical'; source: string; message: string; created_at: string; read: boolean;
}
export interface Overview {
  environments: number; profiles: number; profiles_running: number; proxies: number; proxies_running: number;
  nodes: number; nodes_online: number; runs_active: number; history: Sample[];
  api: { requests: number; errors: number; average_ms: number }; activity: AuditEntry[] | null;
}
export interface SettingsView {
  settings: {
    egress_echo_url: string; egress_echo_url_v6: string; browser_path: string; run_retention_days: number; stun_url: string;
    geoip_city_db: string; geoip_asn_db: string; keep_network_history: boolean; inspection_retention_days: number;
  };
  capabilities: Capability[]; identity: { id: string; support: string; detail: string }[];
  browsers: { kind: string; path: string; version: string | null }[]; data_dir: string; address: string; tls: boolean;
}
