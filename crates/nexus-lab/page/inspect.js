// Reads what this browser reports about itself and sends it to NEXUS on this
// computer. It changes nothing and contacts no other server.
'use strict';

const properties = [];

/** Run one reading. A reading that fails is reported as such, never guessed. */
async function read(category, id, method, reader, limitation) {
  const property = { category, id, method, status: 'supported', value: null, limitation: limitation ?? null, at: null };
  try {
    const timeout = new Promise((_, reject) => setTimeout(() => reject(new Error('no answer in time')), 6000));
    const value = await Promise.race([reader(), timeout]);
    if (value === undefined) property.status = 'unsupported';
    else if (value === null) property.status = 'unavailable';
    else if (value instanceof Status) Object.assign(property, value);
    else property.value = value;
  } catch (error) {
    property.status = error.name === 'SecurityError' || error.name === 'NotAllowedError' ? 'restricted' : 'unavailable';
    property.limitation = String(error.message || error.name).slice(0, 200);
  }
  property.at = new Date().toISOString();
  properties.push(property);
}

class Status {
  constructor(status, limitation) {
    this.status = status;
    this.limitation = limitation;
  }
}

async function digest(data) {
  const hash = await crypto.subtle.digest('SHA-256', data);
  return [...new Uint8Array(hash)].map((b) => b.toString(16).padStart(2, '0')).join('').slice(0, 32);
}

async function navigatorDetails() {
  const n = navigator;
  await read('navigator', 'user_agent', 'navigator.userAgent', () => n.userAgent, 'A text that any browser can choose freely.');
  await read('navigator', 'platform', 'navigator.platform', () => n.platform, 'Browsers often report a fixed, simplified value.');
  await read('navigator', 'client_hints', 'navigator.userAgentData', async () => {
    if (!n.userAgentData) return undefined;
    const wanted = ['architecture', 'bitness', 'model', 'platformVersion', 'fullVersionList'];
    const hints = await n.userAgentData.getHighEntropyValues(wanted);
    return {
      platform: hints.platform, platform_version: hints.platformVersion, mobile: hints.mobile, architecture: hints.architecture,
      bitness: hints.bitness, model: hints.model, brands: (hints.fullVersionList ?? hints.brands).map((b) => `${b.brand} ${b.version}`),
    };
  }, 'Only Chromium-family browsers, only on secure pages.');
  await read('navigator', 'language', 'navigator.language', () => n.language);
  await read('navigator', 'languages', 'navigator.languages', () => [...n.languages]);
  await read('navigator', 'timezone', 'Intl.DateTimeFormat', () => Intl.DateTimeFormat().resolvedOptions().timeZone);
  await read('navigator', 'utc_offset_minutes', 'Date.getTimezoneOffset', () => -new Date().getTimezoneOffset());
  await read('navigator', 'hardware_concurrency', 'navigator.hardwareConcurrency', () => n.hardwareConcurrency, 'Logical processors. Some browsers limit the value.');
  await read('navigator', 'device_memory', 'navigator.deviceMemory', () => n.deviceMemory, 'Rounded and limited by the browser. Chromium family only.');
  await read('navigator', 'max_touch_points', 'navigator.maxTouchPoints', () => n.maxTouchPoints);
  await read('navigator', 'touch_events', "'ontouchstart' in window", () => 'ontouchstart' in window);
  await read('navigator', 'pointer', 'matchMedia', () => (matchMedia('(pointer: coarse)').matches ? 'coarse' : matchMedia('(pointer: fine)').matches ? 'fine' : 'none'));
  await read('navigator', 'remote_controlled', 'navigator.webdriver', () => n.webdriver === true, 'True while automation or a device test controls the browser.');
}

async function screenDetails() {
  const s = screen;
  await read('screen', 'screen_size', 'screen.width / height', () => ({ width: s.width, height: s.height }), 'In CSS pixels, after scaling.');
  await read('screen', 'available_size', 'screen.availWidth / availHeight', () => ({ width: s.availWidth, height: s.availHeight }));
  await read('screen', 'window_size', 'window.outerWidth / innerWidth', () => ({ outer_width: outerWidth, outer_height: outerHeight, inner_width: innerWidth, inner_height: innerHeight }));
  await read('screen', 'device_pixel_ratio', 'window.devicePixelRatio', () => devicePixelRatio, 'Includes the zoom level of the page.');
  await read('screen', 'color_depth', 'screen.colorDepth', () => s.colorDepth);
  await read('screen', 'pixel_depth', 'screen.pixelDepth', () => s.pixelDepth);
  await read('screen', 'orientation', 'screen.orientation', () => s.orientation?.type);
}

function webgl(kind) {
  const gl = document.createElement('canvas').getContext(kind);
  if (!gl) return undefined;
  const info = gl.getExtension('WEBGL_debug_renderer_info');
  const result = {
    version: gl.getParameter(gl.VERSION), shading_language: gl.getParameter(gl.SHADING_LANGUAGE_VERSION),
    vendor: gl.getParameter(info ? info.UNMASKED_VENDOR_WEBGL : gl.VENDOR),
    renderer: gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER),
    max_texture_size: gl.getParameter(gl.MAX_TEXTURE_SIZE), extensions: gl.getSupportedExtensions().sort(),
  };
  gl.getExtension('WEBGL_lose_context')?.loseContext();
  return result;
}

async function graphicsDetails() {
  await read('graphics', 'webgl', 'WebGL context', () => webgl('webgl'), 'Names come from the graphics driver. Some browsers hide them.');
  await read('graphics', 'webgl2', 'WebGL 2 context', () => webgl('webgl2'));
  await read('graphics', 'webgpu', 'navigator.gpu', async () => {
    if (!navigator.gpu) return undefined;
    const adapter = await navigator.gpu.requestAdapter();
    if (!adapter) return null;
    const { vendor, architecture } = adapter.info ?? {};
    return { vendor, architecture, features: [...adapter.features].sort() };
  });
  await read('graphics', 'canvas', 'SHA-256 of a drawn image', async () => {
    const canvas = Object.assign(document.createElement('canvas'), { width: 240, height: 60 });
    const context = canvas.getContext('2d');
    if (!context) return undefined;
    context.font = '18px sans-serif';
    context.fillStyle = '#0b6b5f';
    context.fillRect(10, 10, 80, 30);
    context.fillStyle = 'rgba(200, 60, 20, 0.7)';
    context.fillText('NEXUS OS 0123 \u{1F310}', 12, 32);
    context.arc(200, 30, 20, 0, 5);
    context.stroke();
    return digest(context.getImageData(0, 0, 240, 60).data);
  }, 'Depends on the browser, graphics driver and fonts. Not a unique number of this computer.');
}

async function audioDetails() {
  await read('audio', 'audio_context', 'AudioContext', async () => {
    if (!window.AudioContext) return undefined;
    const context = new AudioContext();
    const result = { sample_rate: context.sampleRate, output_channels: context.destination.maxChannelCount };
    await context.close();
    return result;
  });
  await read('audio', 'audio_formats', 'canPlayType', () => {
    const audio = document.createElement('audio');
    const types = { mp3: 'audio/mpeg', aac: 'audio/mp4; codecs="mp4a.40.2"', opus: 'audio/ogg; codecs="opus"', flac: 'audio/flac', wav: 'audio/wav' };
    return Object.entries(types).filter(([, type]) => audio.canPlayType(type)).map(([name]) => name);
  });
  await read('audio', 'audio_rendering', 'SHA-256 of rendered sound', async () => {
    if (!window.OfflineAudioContext) return undefined;
    const context = new OfflineAudioContext(1, 5000, 44100);
    const oscillator = new OscillatorNode(context, { type: 'triangle', frequency: 1000 });
    oscillator.connect(new DynamicsCompressorNode(context)).connect(context.destination);
    oscillator.start();
    const buffer = await context.startRendering();
    return digest(buffer.getChannelData(0));
  }, 'Depends on the browser version and processor type.');
}

async function fontDetails() {
  const candidates = [
    'Arial', 'Arial Black', 'Calibri', 'Cambria', 'Comic Sans MS', 'Consolas', 'Courier New', 'Georgia', 'Impact', 'Segoe UI', 'Tahoma', 'Times New Roman',
    'Trebuchet MS', 'Verdana', 'Helvetica Neue', 'Menlo', 'Monaco', 'Avenir', 'SF Pro Text', 'Geneva', 'DejaVu Sans', 'Liberation Sans', 'Noto Sans',
    'Ubuntu', 'Cantarell', 'Roboto', 'Noto Color Emoji', 'Apple Color Emoji', 'Segoe UI Emoji',
  ];
  await read('fonts', 'fonts', 'text width comparison', () => {
    const context = document.createElement('canvas').getContext('2d');
    const width = (font) => {
      context.font = `64px ${font}`;
      return context.measureText('mmmmwwwiiill0123@').width;
    };
    const fallbacks = ['monospace', 'serif'];
    return candidates.filter((name) => fallbacks.some((fallback) => width(`"${name}", ${fallback}`) !== width(fallback)));
  }, `Tests ${candidates.length} well-known names. Other installed fonts are not listed.`);
  await read('fonts', 'font_api', 'window.queryLocalFonts', () => ('queryLocalFonts' in window ? new Status('restricted', 'The browser asks the user before it lists fonts.') : undefined));
}

async function storageDetails() {
  const works = (storage) => {
    storage.setItem('nexus-test', '1');
    const found = storage.getItem('nexus-test') === '1';
    storage.removeItem('nexus-test');
    return found;
  };
  await read('storage', 'cookies', 'write and read', () => {
    document.cookie = 'nexus_test=1; SameSite=Strict; Max-Age=5';
    const found = document.cookie.includes('nexus_test=1');
    document.cookie = 'nexus_test=; Max-Age=0';
    return found;
  });
  await read('storage', 'local_storage', 'write and read', () => works(localStorage));
  await read('storage', 'session_storage', 'write and read', () => works(sessionStorage));
  await read('storage', 'indexed_db', 'open and delete', () => new Promise((resolve, reject) => {
    if (!window.indexedDB) return resolve(undefined);
    const request = indexedDB.open('nexus-test');
    request.onerror = () => reject(request.error);
    request.onsuccess = () => { request.result.close(); indexedDB.deleteDatabase('nexus-test'); resolve(true); };
  }));
  await read('storage', 'cache_api', 'open and delete', async () => {
    if (!window.caches) return undefined;
    await caches.open('nexus-test');
    return caches.delete('nexus-test');
  });
  await read('storage', 'storage_quota', 'navigator.storage.estimate', async () => (navigator.storage?.estimate ? (await navigator.storage.estimate()).quota : undefined), 'An estimate in bytes. Browsers may round it.');
  await read('storage', 'service_worker', 'navigator.serviceWorker', () => ('serviceWorker' in navigator ? true : undefined));
}

function iceCandidates(stun) {
  return new Promise((resolve, reject) => {
    if (!window.RTCPeerConnection) return resolve(undefined);
    const connection = new RTCPeerConnection({ iceServers: stun ? [{ urls: stun }] : [] });
    const found = [];
    const finish = () => { connection.close(); resolve(found); };
    connection.onicecandidate = ({ candidate }) => {
      if (!candidate) return finish();
      const parts = candidate.candidate.split(' ');
      if (parts.length > 7) found.push({ type: parts[7], protocol: parts[2].toLowerCase(), address: parts[4] });
    };
    connection.createDataChannel('nexus');
    connection.createOffer().then((offer) => connection.setLocalDescription(offer)).catch(reject);
    setTimeout(finish, 4000);
  });
}

async function apiDetails(settings) {
  await read('api', 'webrtc', 'RTCPeerConnection', () => (window.RTCPeerConnection ? true : undefined));
  await read('api', 'webrtc_local', 'ICE without a server', () => iceCandidates(''), 'Names ending in .local hide the real address.');
  await read('api', 'webrtc_public', 'ICE with your STUN server', () => (settings.stun ? iceCandidates(settings.stun) : new Status('not_tested', 'Needs the address of a STUN server in the settings.')));
  await read('api', 'network_information', 'navigator.connection', () => {
    const c = navigator.connection;
    return c && { effective_type: c.effectiveType, downlink_mbps: c.downlink, round_trip_ms: c.rtt, data_saver: c.saveData };
  }, 'Rounded estimates. Chromium family only.');
  await read('api', 'permissions', 'navigator.permissions.query', async () => {
    if (!navigator.permissions) return undefined;
    const states = {};
    for (const name of ['geolocation', 'notifications', 'camera', 'microphone', 'clipboard-read']) {
      try {
        states[name] = (await navigator.permissions.query({ name })).state;
      } catch {
        states[name] = 'unknown';
      }
    }
    return states;
  });
  await read('api', 'media_devices', 'enumerateDevices', async () => {
    if (!navigator.mediaDevices) return undefined;
    const counts = {};
    for (const { kind } of await navigator.mediaDevices.enumerateDevices()) counts[kind] = (counts[kind] ?? 0) + 1;
    return counts;
  }, 'Without permission the browser hides names and exact numbers.');
  await read('api', 'video_decoding', 'mediaCapabilities.decodingInfo', async () => {
    if (!navigator.mediaCapabilities) return undefined;
    const types = { h264: 'video/mp4; codecs="avc1.640028"', hevc: 'video/mp4; codecs="hvc1.1.6.L93.B0"', vp9: 'video/webm; codecs="vp09.00.10.08"', av1: 'video/mp4; codecs="av01.0.04M.08"' };
    const result = {};
    for (const [name, contentType] of Object.entries(types)) {
      const video = { contentType, width: 1920, height: 1080, bitrate: 5e6, framerate: 30 };
      const { supported, powerEfficient } = await navigator.mediaCapabilities.decodingInfo({ type: 'file', video });
      result[name] = supported ? (powerEfficient ? 'efficient' : 'supported') : 'unsupported';
    }
    return result;
  });
  await read('api', 'device_access', 'feature check', () => Object.fromEntries(['bluetooth', 'usb', 'hid', 'serial', 'getBattery', 'getGamepads', 'share'].map((name) => [name, name in navigator])));
}

(async () => {
  const state = document.getElementById('state');
  try {
    const settings = await (await fetch('settings')).json();
    await navigatorDetails();
    await screenDetails();
    await graphicsDetails();
    await audioDetails();
    await fontDetails();
    await storageDetails();
    await apiDetails(settings);
    const response = await fetch('result', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(properties) });
    if (!response.ok) throw new Error(`answer ${response.status}`);
    state.textContent = 'Done. You can close this page. / Selesai. Halaman ini boleh ditutup.';
  } catch (error) {
    state.textContent = `The result could not be sent: ${error.message}`;
  }
})();
