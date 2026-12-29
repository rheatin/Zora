/*
 * Purely synthetic, desensitized mock data + in-memory RPC dispatcher for
 * the Zora Cloudflare Workers interactive demo. Zero real router data.
 */
(function () {
	'use strict';

	var NOW = function () { return Math.floor(Date.now() / 1000); };
	var START_TS = NOW() - 86400 * 6 - 3600 * 5 - 1240;
	var pad2 = function (n) { n = Number(n) || 0; return (n < 10 ? '0' : '') + n; };
	var fmtYmd = function (dt) { return dt.getFullYear() + '-' + pad2(dt.getMonth() + 1) + '-' + pad2(dt.getDate()); };

	var DEVICES = [
		{ mac: '02:11:22:33:44:01', ip: '192.168.10.11', host: 'Studio-MacBook', vendor: 'Apple', device_type: 'laptop', icon: 'laptop', online: true, trusted: true, blocked: false, group: 'Work', d_dn: 1840000, d_up: 320000, p_dn: 4120000, p_up: 610000, direct: 642000000, proxy: 1200000000 },
		{ mac: '02:11:22:33:44:02', ip: '192.168.10.12', host: 'iPhone-16-Pro', vendor: 'Apple', device_type: 'phone', icon: 'phone', online: true, trusted: true, blocked: false, group: 'Family', d_dn: 420000, d_up: 85000, p_dn: 1290000, p_up: 145000, direct: 318000000, proxy: 606000000 },
		{ mac: '02:11:22:33:44:03', ip: '192.168.10.20', host: 'Apple-TV-4K', vendor: 'Apple', device_type: 'tv', icon: 'tv', online: true, trusted: true, blocked: false, group: 'Living', d_dn: 95000, d_up: 12000, p_dn: 6820000, p_up: 118000, direct: 1140000000, proxy: 5040000000 },
		{ mac: '02:11:22:33:44:04', ip: '192.168.10.25', host: 'Home-NAS', vendor: 'Synology', device_type: 'nas', icon: 'nas', online: true, trusted: true, blocked: false, group: 'Infra', d_dn: 340000, d_up: 780000, p_dn: 54000, p_up: 42000, direct: 3820000000, proxy: 470000000 },
		{ mac: '02:11:22:33:44:05', ip: '192.168.10.31', host: 'PS5-Console', vendor: 'Sony', device_type: 'console', icon: 'gamepad', online: true, trusted: true, blocked: false, group: 'Living', d_dn: 120000, d_up: 64000, p_dn: 260000, p_up: 58000, direct: 1180000000, proxy: 340000000 },
		{ mac: '02:11:22:33:44:06', ip: '192.168.10.42', host: 'iPad-Air', vendor: 'Apple', device_type: 'tablet', icon: 'tablet', online: false, trusted: true, blocked: false, group: 'Family', d_dn: 0, d_up: 0, p_dn: 0, p_up: 0, direct: 184000000, proxy: 228000000 },
		{ mac: '02:11:22:33:44:07', ip: '192.168.10.55', host: 'HomePod-Mini', vendor: 'Apple', device_type: 'speaker', icon: 'speaker', online: true, trusted: true, blocked: false, group: 'IoT', d_dn: 42000, d_up: 15000, p_dn: 0, p_up: 0, direct: 68000000, proxy: 0 },
		{ mac: '02:11:22:33:44:08', ip: '192.168.10.61', host: 'Desk-Camera', vendor: 'Aqara', device_type: 'camera', icon: 'camera', online: true, trusted: true, blocked: true, block_source: 'curfew', group: 'IoT', d_dn: 0, d_up: 0, p_dn: 0, p_up: 0, direct: 18500000, proxy: 0 }
	];

	var GROUPS = [
		{ id: '1', name: 'IoT', policy: 'wan_only', macs: ['02:11:22:33:44:07', '02:11:22:33:44:08'], blocked: true, blocked_until: 0, schedules: [] },
		{ id: '2', name: 'Living', policy: 'isolate', macs: ['02:11:22:33:44:03', '02:11:22:33:44:05'], blocked: false, blocked_until: 0, schedules: [{ id: 's1', name: 'Weekday Night', days: [1, 2, 3, 4, 5], start: '00:30', stop: '06:30', enabled: true, mode: 'weekly' }] },
		{ id: '3', name: 'Family', policy: 'wan_only', macs: ['02:11:22:33:44:02', '02:11:22:33:44:06'], blocked: false, blocked_until: 0, schedules: [] }
	];

	var APPS = [
		{ name: 'YouTube', app: 'YouTube', class: 'streaming', icon: 'youtube', bytes: 4820000000, mode: 'proxy', direct: 0, proxy: 4820000000, dd: 0, du: 0, pd: 4580000000, pu: 240000000, dn_bytes: 4580000000, up_bytes: 240000000, dev_count: 3, hits: 1240, mins: 168 },
		{ name: 'Apple', app: 'Apple', class: 'system', icon: 'apple', bytes: 2910000000, mode: 'direct', direct: 2910000000, proxy: 0, dd: 2620000000, du: 290000000, pd: 0, pu: 0, dn_bytes: 2620000000, up_bytes: 290000000, dev_count: 4, hits: 890, mins: 210 },
		{ name: 'GitHub', app: 'GitHub', class: 'dev', icon: 'github', bytes: 1640000000, mode: 'proxy', direct: 0, proxy: 1640000000, dd: 0, du: 0, pd: 1320000000, pu: 320000000, dn_bytes: 1320000000, up_bytes: 320000000, dev_count: 2, hits: 512, mins: 94 },
		{ name: '微信', app: '微信', class: 'social', icon: 'wechat', bytes: 1120000000, mode: 'direct', direct: 1120000000, proxy: 0, dd: 840000000, du: 280000000, pd: 0, pu: 0, dn_bytes: 840000000, up_bytes: 280000000, dev_count: 3, hits: 1980, mins: 142 },
		{ name: 'ChatGPT', app: 'ChatGPT', class: 'ai', icon: 'openai', bytes: 685000000, mode: 'proxy', direct: 0, proxy: 685000000, dd: 0, du: 0, pd: 590000000, pu: 95000000, dn_bytes: 590000000, up_bytes: 95000000, dev_count: 2, hits: 320, mins: 68 },
		{ name: 'Bilibili', app: 'Bilibili', class: 'streaming', icon: 'bilibili', bytes: 612000000, mode: 'direct', direct: 612000000, proxy: 0, dd: 560000000, du: 52000000, pd: 0, pu: 0, dn_bytes: 560000000, up_bytes: 52000000, dev_count: 2, hits: 410, mins: 54 },
		{ name: 'Google', app: 'Google', class: 'search', icon: 'google', bytes: 498000000, mode: 'proxy', direct: 0, proxy: 498000000, dd: 0, du: 0, pd: 420000000, pu: 78000000, dn_bytes: 420000000, up_bytes: 78000000, dev_count: 3, hits: 640, mins: 82 },
		{ name: 'Steam', app: 'Steam', class: 'gaming', icon: 'steam', bytes: 324000000, mode: 'direct', direct: 324000000, proxy: 0, dd: 280000000, du: 44000000, pd: 0, pu: 0, dn_bytes: 280000000, up_bytes: 44000000, dev_count: 2, hits: 94, mins: 46 }
	];

	var APP_HOSTS = {
		'YouTube': { cls: 'streaming', outbound: 'Video · Singapore 01', hosts: [['rr1.example-video.net', ['198.51.100.21', '198.51.100.22'], 0.62], ['i.ytimg.example.com', ['198.51.100.24'], 0.24], ['youtubei.exampleapis.com', ['198.51.100.28'], 0.14]], sigs: ['googlevideo.com', 'youtube.com', 'ytimg.com'], learned: ['198.51.100.21', '198.51.100.22'] },
		'Apple': { cls: 'system', outbound: 'direct', hosts: [['updates.example-apple.cn', ['203.0.113.34'], 0.56], ['icloud.example.cn', ['203.0.113.35'], 0.28], ['swcdn.example-apple.cn', ['203.0.113.36'], 0.16]], sigs: ['apple.com', 'icloud.com', 'mzstatic.com'], learned: ['203.0.113.34', '203.0.113.35'] },
		'GitHub': { cls: 'dev', outbound: 'Dev · Tokyo 01', hosts: [['api.github.com', ['198.51.100.34'], 0.44], ['objects.githubusercontent.com', ['198.51.100.35', '198.51.100.36'], 0.38], ['github.com', ['198.51.100.37'], 0.18]], sigs: ['github.com', 'githubusercontent.com'], learned: ['198.51.100.34'] },
		'微信': { cls: 'social', outbound: 'direct', hosts: [['res.wx.example.cn', ['203.0.113.88'], 0.52], ['szextshort.wx.example.cn', ['203.0.113.89'], 0.31], ['mmbiz.wx.example.cn', ['203.0.113.90'], 0.17]], sigs: ['weixin.qq.com', 'qpic.cn'], learned: ['203.0.113.88', '203.0.113.89'] },
		'ChatGPT': { cls: 'ai', outbound: 'AI · Los Angeles 01', hosts: [['chatgpt.example.com', ['198.51.100.60'], 0.58], ['api.openai.example.com', ['198.51.100.61'], 0.28], ['cdn.oaistatic.example.com', ['198.51.100.62'], 0.14]], sigs: ['openai.com', 'chatgpt.com'], learned: ['198.51.100.60'] },
		'Bilibili': { cls: 'streaming', outbound: 'direct', hosts: [['upos-sz.example-bili.cn', ['203.0.113.10'], 0.64], ['api.bilibili.example.cn', ['203.0.113.11'], 0.22], ['i0.hdslb.example.cn', ['203.0.113.12'], 0.14]], sigs: ['bilibili.com', 'hdslb.com'], learned: ['203.0.113.10'] },
		'Google': { cls: 'search', outbound: 'Dev · Tokyo 01', hosts: [['www.google.example.com', ['198.51.100.41'], 0.48], ['clients2.exampleusercontent.com', ['198.51.100.42'], 0.32], ['fonts.exampleapis.com', ['198.51.100.43'], 0.20]], sigs: ['google.com', 'gstatic.com'], learned: ['198.51.100.41'] },
		'Steam': { cls: 'gaming', outbound: 'direct', hosts: [['dl.steam.example.cn', ['203.0.113.48'], 0.68], ['steamcommunity.example.com', ['198.51.100.71'], 0.20], ['203.0.113.99', ['203.0.113.99'], 0.12]], sigs: ['steampowered.com', 'steamcontent.com'], learned: ['203.0.113.48', '203.0.113.99'] }
	};

	var PREFS = { wallpaper: 'solid', poll_interval: 2, palette: 'default', lang: 'auto', bento_layout: null };
	var FEATURES = { adblock: true, appid: true, dns_learn: true, dns_radar: true, feeds: true, game_qos: true, presence: true, wg: true, profile: 'full' };

	var BLOCKED_DOMAINS = [
		'ads.example.com', 'tracker.demo.net', 'telemetry.sample.org',
		'metrics.analytics.example', 'banner.cdn.example.net', 'beacon.ad.sample.io'
	];
	var ALLOW_DOMAINS = [
		{ name: 't.co', note: 'Shortener', since: NOW() - 86400 * 3 },
		{ name: 'cdn.example.org', note: 'Allowlisted', since: NOW() - 86400 }
	];
	var AUTODIRECT_FOUND = [
		{ domain: 'static.example.org', bytes: 2840000, hits: 14, in_priority: false },
		{ domain: 'assets.demo-cdn.net', bytes: 924000, hits: 6, in_priority: true },
		{ domain: 'updates.sample.io', bytes: 412000, hits: 3, in_priority: false }
	];
	var AUTODIRECT_PRIORITIES = ['assets.demo-cdn.net', 'mirrors.example.cn'];
	var QOS_RULES = [
		{ id: '1', ip: '192.168.10.31', app: 'PS5-Console', dscp: 'ef', cls: 'ef', tag: 'PS5-Console · udp/3074', active_now: true, packets: 84210, bytes: 18420000 },
		{ id: '2', ip: '192.168.10.11', app: 'Zoom', dscp: 'cs4', cls: 'cs4', tag: 'Zoom · udp/8801', active_now: true, packets: 12450, bytes: 9640000 },
		{ id: '3', ip: '192.168.10.25', app: 'Home-NAS', dscp: 'cs1', cls: 'cs1', tag: 'Home-NAS · tcp/22', active_now: true, packets: 6480, bytes: 4210000 }
	];

	var RING = [];
	(function initRing() {
		var t = NOW() - 179;
		for (var i = 0; i < 180; i++) {
			var wave = Math.sin(i / 8) * 0.35 + Math.cos(i / 17) * 0.25 + 1.0;
			var dd = Math.round(2200000 * wave + Math.random() * 450000);
			var du = Math.round(520000 * wave + Math.random() * 140000);
			var pd = Math.round(4800000 * wave + Math.random() * 900000);
			var pu = Math.round(780000 * wave + Math.random() * 180000);
			RING.push({ ts: t + i, direct_dn: dd, direct_up: du, proxy_dn: pd, proxy_up: pu, direct_down: dd, proxy_down: pd, d_dn: dd, d_up: du, p_dn: pd, p_up: pu });
		}
	})();

	function tickRing() {
		var now = NOW();
		var last = RING[RING.length - 1];
		if (!last || now <= last.ts) return last;
		var i = now % 1000;
		var wave = Math.sin(i / 7) * 0.35 + Math.cos(i / 15) * 0.2 + 1.0;
		var dd = Math.round(2100000 * wave + Math.random() * 600000);
		var du = Math.round(480000 * wave + Math.random() * 180000);
		var pd = Math.round(4600000 * wave + Math.random() * 1100000);
		var pu = Math.round(720000 * wave + Math.random() * 210000);
		var pt = { ts: now, direct_dn: dd, direct_up: du, proxy_dn: pd, proxy_up: pu, direct_down: dd, proxy_down: pd, d_dn: dd, d_up: du, p_dn: pd, p_up: pu };
		RING.push(pt);
		if (RING.length > 180) RING.shift();
		return pt;
	}

	function findDev(ip, mac) {
		for (var i = 0; i < DEVICES.length; i++) {
			if ((ip && DEVICES[i].ip === ip) || (mac && DEVICES[i].mac === mac)) return DEVICES[i];
		}
		return DEVICES[0];
	}

	function findApp(name) {
		var want = String(name || '').toLowerCase();
		for (var i = 0; i < APPS.length; i++) {
			if (APPS[i].name.toLowerCase() === want) return APPS[i];
		}
		return APPS[0];
	}

	function buildCapabilities() {
		return {
			success: true, running: true,
			proxy_engine: 'honk', proxy_label: 'Honk', proxy_active: true,
			autodirect: true, dns_learn: true, domain_log: true,
			has_tcpdump: true, geoip_ready: true, has_geoip: true, dnsmasq: true,
			qosmate: true, wg_home: true, lucky: true, tunnels: true,
			mem_mb: 2048, mem_total_mb: 2048, recommend_full: false,
			features: Object.assign({}, FEATURES),
			ebpf: { active: true, attached: true, dns_cache_entries: 428 },
			deps: {
				proxy: { status: 'running', installed: true, running: true, engine: 'Honk' },
				autodirect: { status: 'running', installed: true, running: true, engine: 'Honk', has_jq: true },
				dns_learn: { status: 'running', installed: true, running: true, ebpf: true },
				qosmate: { status: 'running', installed: true, running: true },
				wg: { status: 'running', installed: true, running: true },
				appid: { status: 'running', installed: true, running: true, has_tcpdump: true },
				geoip: { status: 'running', installed: true, running: true },
				dnsmasq: { status: 'running', installed: true, running: true }
			}
		};
	}

	function buildAutoDirect() {
		return {
			success: true, running: true,
			available: true, writable: true, enabled: true, run_hour: 2,
			last_run: { updated: NOW() - 3600 * 6, members_count: 12, status: 'ok', error: '', consecutive_failures: 0 },
			members_count: 12, found_count: AUTODIRECT_FOUND.length, queued_count: AUTODIRECT_PRIORITIES.length,
			candidates: AUTODIRECT_FOUND.slice(), found: AUTODIRECT_FOUND.slice(),
			priorities: AUTODIRECT_PRIORITIES.slice(),
			dry_run: { running: false, ts: 0, log: [] },
			members: [], exclude: ['example-bank.com'],
			groups: ['direct', 'Final', 'AI', 'Dev', 'Video', 'Social']
		};
	}

	function buildSysHealth() {
		var now = NOW();
		var cpu = 12 + Math.round(Math.random() * 6);
		var memUsed = 384, memTotal = 2048;
		return {
			success: true, running: true,
			system: { cpu_pct: cpu, load1: 0.42, load5: 0.38, load15: 0.31, uptime_s: now - START_TS, uptime_sec: now - START_TS, oom_count: 0, cpu_cores: 4, temp_c: 44 },
			memory: { used_kb: memUsed * 1024, total_kb: memTotal * 1024, pct: Math.round(memUsed * 1000 / memTotal) / 10 },
			conntrack: { count: 1428, max: 65536, pct: 2.2 },
			storage: { used_mb: 48, total_mb: 1024, pct: 4.7 },
			services: [
				{ id: 'honk', ok: true, installed: true, optional: true },
				{ id: 'qosmate', ok: true, installed: true, optional: true },
				{ id: 'wghome', ok: true, installed: true, optional: true },
				{ id: 'lucky', ok: true, installed: true, optional: true },
				{ id: 'dnsmasq', ok: true, installed: true, optional: false }
			],
			gateway: {
				cpu_pct: cpu, mem_used_mb: memUsed, mem_total_mb: memTotal, temp_c: 44,
				cpu_model: 'Intel N100 (Demo)', cpu_cores: 4, openwrt_ver: '25.12.7', kernel: '6.12.112',
				uptime_s: now - START_TS, uptime_sec: now - START_TS,
				wan_dev: 'pppoe-wan', wan_phys: 'eth1', wan_up: true, wan_ip: '203.0.113.42',
				wan_loc: { country: 'CN', province: '上海', city: '上海', isp: 'China Telecom', cc: 'CN' },
				wan_isp: 'China Telecom', wan_latency_ms: 14, wan_latency: { cn_ms: 14, intl_ms: 76, dns_ms: 8 },
				lan_dev: 'br-lan', lan_phys: 'eth0', lan_ip: '192.168.10.1', dnssec_proxy: true,
				services: [
					{ id: 'honk', ok: true, installed: true, optional: true },
					{ id: 'qosmate', ok: true, installed: true, optional: true },
					{ id: 'wghome', ok: true, installed: true, optional: true },
					{ id: 'lucky', ok: true, installed: true, optional: true },
					{ id: 'dnsmasq', ok: true, installed: true, optional: false }
				]
			}
		};
	}

	function buildDashboard() {
		return {
			success: true, running: true,
			devices_total: DEVICES.length,
			devices_online: DEVICES.filter(function (d) { return d.online; }).length,
			devices_blocked: DEVICES.filter(function (d) { return d.blocked; }).length,
			ips_blocked: 142, ips_auto: 18,
			logins_ok_today: 6, logins_fail_today: 2, logins_fail_24h: 14,
			schedules: 1, schedules_active: 0, groups: GROUPS.length, ports: 2, channels: 2,
			auto_enabled: true, threshold: 5, window: 600, ttl: 86400,
			health_ok: true, health_failing: 0, trusted: DEVICES.length, pending: 0,
			panic_on: false, ipv6_on: true,
			adblock_feature: true, adblock_enabled: true, adblock_count: 113068,
			proxy_active: true
		};
	}

	function buildDevices() {
		return {
			success: true, running: true,
			devices: DEVICES.map(function (d) {
				var j = d.online ? (0.85 + Math.random() * 0.3) : 0;
				var ddb = Math.round(d.d_dn * j), dub = Math.round(d.d_up * j);
				var pdb = Math.round(d.p_dn * j), pub = Math.round(d.p_up * j);
				return {
					mac: d.mac, ip: d.ip, host: d.host, name: d.host, vendor: d.vendor,
					device_type: d.device_type, icon: d.icon, group: d.group,
					online: d.online, trusted: d.trusted, blocked: d.blocked, block_source: d.block_source || '',
					is_new: false, conns: d.online ? Math.floor(8 + Math.random() * 24) : 0,
					direct: d.direct, proxy: d.proxy, total: d.direct + d.proxy,
					direct_dn: Math.round(d.direct * 0.85), direct_up: Math.round(d.direct * 0.15),
					proxy_dn: Math.round(d.proxy * 0.88), proxy_up: Math.round(d.proxy * 0.12),
					direct_dn_bps: ddb, direct_up_bps: dub, proxy_dn_bps: pdb, proxy_up_bps: pub,
					dn_bps: ddb + pdb, up_bps: dub + pub
				};
			})
		};
	}

	function buildTrafficLive() {
		var cur = tickRing();
		var sum = { direct_dn: 0, direct_up: 0, proxy_dn: 0, proxy_up: 0 };
		for (var i = 0; i < DEVICES.length; i++) {
			sum.direct_dn += Math.round(DEVICES[i].direct * 0.85);
			sum.direct_up += Math.round(DEVICES[i].direct * 0.15);
			sum.proxy_dn += Math.round(DEVICES[i].proxy * 0.88);
			sum.proxy_up += Math.round(DEVICES[i].proxy * 0.12);
		}
		var totDirect = sum.direct_dn + sum.direct_up, totProxy = sum.proxy_dn + sum.proxy_up;
		return {
			success: true, running: true, range: 'today', proxy_active: true,
			summary: { ts: cur.ts, direct_dn_bps: cur.direct_dn, direct_up_bps: cur.direct_up, proxy_dn_bps: cur.proxy_dn, proxy_up_bps: cur.proxy_up, dn_bps: cur.direct_dn + cur.proxy_dn, up_bps: cur.direct_up + cur.proxy_up },
			current: cur, now: cur,
			totals: Object.assign({}, sum, { direct: totDirect, proxy: totProxy, total: totDirect + totProxy }),
			devices: buildDevices().devices, points: RING.slice(-90), series: RING.slice(), ring: RING.slice()
		};
	}

	function buildProxyMap() {
		var nodes = [
			{ id: 'sg-01', name: 'Singapore 01', raw_name: 'Singapore 01', cc: 'SG', country: '新加坡', lat: 1.35, lon: 103.82, proto: 'VLESS', latency_ms: 48.2, rtt_ms: 48.2, active_flows: 22, total_bytes: 4280000000, bytes_total: 4280000000, rate_bps: 3820000, groups: ['Video', 'Final', 'Auto'] },
			{ id: 'jp-01', name: 'Tokyo 01', raw_name: 'Tokyo 01', cc: 'JP', country: '日本', lat: 35.68, lon: 139.65, proto: 'VLESS', latency_ms: 62.4, rtt_ms: 62.4, active_flows: 16, total_bytes: 3120000000, bytes_total: 3120000000, rate_bps: 1480000, groups: ['Dev', 'Google', 'AI'] },
			{ id: 'hk-01', name: 'Hong Kong 01', raw_name: 'Hong Kong 01', cc: 'HK', country: '中国香港', lat: 22.32, lon: 114.17, proto: 'TROJAN', latency_ms: 34.1, rtt_ms: 34.1, active_flows: 8, total_bytes: 1840000000, bytes_total: 1840000000, rate_bps: 520000, groups: ['Social', 'Auto'] },
			{ id: 'us-01', name: 'Los Angeles 01', raw_name: 'Los Angeles 01', cc: 'US', country: '美国', lat: 34.05, lon: -118.24, proto: 'VLESS', latency_ms: 148.6, rtt_ms: 148.6, active_flows: 5, total_bytes: 980000000, bytes_total: 980000000, rate_bps: 180000, groups: ['AI', 'Final'] },
			{ id: 'de-01', name: 'Frankfurt 01', raw_name: 'Frankfurt 01', cc: 'DE', country: '德国', lat: 50.11, lon: 8.68, proto: 'TROJAN', latency_ms: 174.3, rtt_ms: 174.3, active_flows: 0, total_bytes: 215000000, bytes_total: 215000000, rate_bps: 0, groups: ['Backup'] },
			{ id: 'gb-01', name: 'London 01', raw_name: 'London 01', cc: 'GB', country: '英国', lat: 51.51, lon: -0.13, proto: 'TROJAN', latency_ms: 188.9, rtt_ms: 188.9, active_flows: 0, total_bytes: 92000000, bytes_total: 92000000, rate_bps: 0, groups: ['Backup'] }
		];
		var regions = nodes.map(function (n) {
			var hosts = n.active_flows ? [
				{ host: 'video.example.com', domain: 'video.example.com', bytes: Math.round(n.bytes_total * 0.48) },
				{ host: 'api.sample.org', domain: 'api.sample.org', bytes: Math.round(n.bytes_total * 0.24) },
				{ host: 'cdn.demo.net', domain: 'cdn.demo.net', bytes: Math.round(n.bytes_total * 0.14) }
			] : [];
			return { cc: n.cc, name: n.country, lat: n.lat, lon: n.lon, node_count: 1, active_flows: n.active_flows, min_latency_ms: n.rtt_ms, min_rtt_ms: n.rtt_ms, total_bytes: n.bytes_total, bytes_total: n.bytes_total, top_hosts: hosts, top_domains: hosts, members: [n] };
		});
		return {
			success: true, running: true, engine: 'honk', engine_label: 'Honk', proxy_mode: 'honk',
			proxy_active: true, active_proxy_flows: 51, active_direct_flows: 18, total_proxy_bytes: 10527000000,
			hub: { cc: 'CN', name: 'Shanghai', lat: 31.23, lon: 121.47 },
			egress_nodes: nodes, egress_regions: regions, nodes: nodes, regions: regions,
			group_now: { Final: 'Singapore 01', Video: 'Singapore 01', Dev: 'Tokyo 01', AI: 'Los Angeles 01' },
			direct_egress: { active_flows: 18, cn_ms: 14, regions: [{ cc: 'CN', name: '中国大陆', active_flows: 18, sample_hosts: ['cdn.example.cn', 'update.example.com'] }] },
			ingresses: [], trusted_proxies: []
		};
	}

	function buildTrend() {
		var now = NOW(), hours = [], baseH = Math.floor(now / 3600) * 3600 - 23 * 3600;
		for (var i = 0; i < 24; i++) {
			var f = Math.sin(i / 3.8) * 0.45 + 0.85;
			var dd = Math.round(280000000 * f), du = Math.round(45000000 * f);
			var pd = Math.round(420000000 * f), pu = Math.round(62000000 * f);
			hours.push({ ts: baseH + i * 3600, direct_dn: dd, direct_up: du, proxy_dn: pd, proxy_up: pu, direct_down: dd, proxy_down: pd, direct: dd + du, proxy: pd + pu, total: dd + du + pd + pu });
		}
		return { success: true, running: true, hours: hours, buckets: hours, days: [] };
	}

	function buildWanPulse() {
		var now = NOW(), pts = [];
		for (var i = 59; i >= 0; i--) {
			pts.push({ ts: now - i * 15, cn_ms: Math.round(12 + Math.random() * 6), intl_ms: Math.round(68 + Math.random() * 24), dns_ms: Math.round(6 + Math.random() * 5), loss: 0 });
		}
		return { success: true, running: true, points: pts, samples: pts, current: pts[pts.length - 1], grade: 'ok', wan_ip: '203.0.113.42' };
	}

	function buildDeviceTimeline() {
		var now = NOW();
		return {
			success: true, running: true,
			summary: { total_devices: DEVICES.length, online_devices: 7 },
			devices: DEVICES.map(function (d) { return { mac: d.mac, ip: d.ip, host: d.host, name: d.host, icon: d.icon, online: d.online }; }),
			events: [
				{ ts: now - 420, mac: '02:11:22:33:44:02', ip: '192.168.10.12', name: 'iPhone-16-Pro', kind: 'online' },
				{ ts: now - 1900, mac: '02:11:22:33:44:06', ip: '192.168.10.42', name: 'iPad-Air', kind: 'offline' },
				{ ts: now - 5400, mac: '02:11:22:33:44:05', ip: '192.168.10.31', name: 'PS5-Console', kind: 'online' },
				{ ts: now - 9200, mac: '02:11:22:33:44:01', ip: '192.168.10.11', name: 'Studio-MacBook', kind: 'online' }
			]
		};
	}

	function buildLiveFlows() {
		return {
			success: true, running: true, mode: 'split', engine_label: 'Honk',
			flows: [
				{ src_ip: '192.168.10.20', src_port: 51422, dev_name: 'Apple-TV-4K', domain: 'rr1.example-video.net', dst_ip: '198.51.100.21', dst_port: 443, dst_geo: '新加坡', dst_cc: 'SG', network: 'tcp', app: 'YouTube', app_class: 'streaming', is_direct: false, is_final: false, outbound: 'Video', node: 'Singapore 01', dn_bps: 6820000, up_bps: 118000, dn: 278000000, up: 6000000, bytes: 284000000 },
				{ src_ip: '192.168.10.11', src_port: 49810, dev_name: 'Studio-MacBook', domain: 'api.github.com', dst_ip: '198.51.100.34', dst_port: 443, dst_geo: '日本', dst_cc: 'JP', network: 'tcp', app: 'GitHub', app_class: 'dev', is_direct: false, is_final: false, outbound: 'Dev', node: 'Tokyo 01', dn_bps: 920000, up_bps: 240000, dn: 34200000, up: 8600000, bytes: 42800000 },
				{ src_ip: '192.168.10.12', src_port: 53201, dev_name: 'iPhone-16-Pro', domain: 'res.wx.example.cn', dst_ip: '203.0.113.88', dst_port: 443, dst_geo: '中国上海', dst_cc: 'CN', network: 'tcp', app: '微信', app_class: 'social', is_direct: true, is_final: false, outbound: 'direct', node: '', dn_bps: 310000, up_bps: 84000, dn: 15200000, up: 4200000, bytes: 19400000 },
				{ src_ip: '192.168.10.31', src_port: 38412, dev_name: 'PS5-Console', domain: '', dst_ip: '203.0.113.99', dst_port: 3478, dst_geo: '中国上海', dst_cc: 'CN', network: 'udp', app: 'Steam', app_class: 'gaming', is_direct: true, is_final: false, outbound: 'direct', node: '', dn_bps: 120000, up_bps: 64000, dn: 8400000, up: 4200000, bytes: 12600000 }
			]
		};
	}

	function buildTagView() {
		return {
			success: true, running: true, iface: 'pppoe-wan',
			classes: [
				{ cls: '1:11', name: 'EF/CS5', bytes: 184200000, packets: 842100 },
				{ cls: '1:12', name: 'CS4/AF41', bytes: 96400000, packets: 214500 },
				{ cls: '1:13', name: 'CS0', bytes: 2480000000, packets: 3120000 },
				{ cls: '1:14', name: 'AF11/CS2', bytes: 320000000, packets: 412000 },
				{ cls: '1:15', name: 'CS1', bytes: 512000000, packets: 384000 }
			],
			marked_total: 7,
			marked_flows: [
				{ dscp_name: 'ef', proto: 'udp', src: '192.168.10.31', dst: '203.0.113.99', dport: 3074, geo: '中国上海', cc: 'CN', bytes: 4210000 },
				{ dscp_name: 'cs5', proto: 'udp', src: '192.168.10.31', dst: '203.0.113.48', dport: 27015, domain: 'relay.steam.example.cn', geo: '中国浙江', cc: 'CN', bytes: 1920000 },
				{ dscp_name: 'cs4', proto: 'udp', src: '192.168.10.11', dst: '198.51.100.77', dport: 8801, domain: 'meet.example.com', geo: '日本', cc: 'JP', bytes: 2840000 },
				{ dscp_name: 'af41', proto: 'udp', src: '192.168.10.11', dst: '203.0.113.15', dport: 3478, geo: '中国广东', cc: 'CN', bytes: 1240000 },
				{ dscp_name: 'af11', proto: 'tcp', src: '192.168.10.20', dst: '203.0.113.10', dport: 443, domain: 'cdn.example.cn', geo: '中国上海', cc: 'CN', bytes: 6420000 },
				{ dscp_name: 'cs2', proto: 'tcp', src: '192.168.10.12', dst: '203.0.113.34', dport: 443, domain: 'updates.example-apple.cn', geo: '中国北京', cc: 'CN', bytes: 3180000 },
				{ dscp_name: 'cs1', proto: 'tcp', src: '192.168.10.25', dst: '198.51.100.88', dport: 22, geo: '德国', cc: 'DE', bytes: 980000 }
			],
			rules: QOS_RULES
		};
	}

	function buildDomainHits() {
		var now = NOW(), series = [], baseH = Math.floor(now / 3600) * 3600 - 23 * 3600;
		for (var i = 0; i < 24; i++) series.push({ ts: baseH + i * 3600, count: Math.round(90 + Math.sin(i / 2.6) * 55 + Math.random() * 60) });
		return {
			success: true, running: true, enabled: true, feature_enabled: true,
			dnssec_proxy: true, dns_learn_active: true, learned_count: 148,
			domain_log: true, retention_days: 30, count: 4286, hit_count: 4286, range: '24h',
			samples: [
				{ host: 'cdn.example.cn', ip: '203.0.113.10', geo: '中国上海', cc: 'CN', app: 'Bilibili', ts: now - 14 },
				{ host: 'img.demo.cn', ip: '203.0.113.21', geo: '中国广东', cc: 'CN', app: '微信', ts: now - 38 },
				{ host: 'api.sample.cn', ip: '203.0.113.34', geo: '中国北京', cc: 'CN', app: 'Apple', ts: now - 76 },
				{ host: 'dl.steam.example.cn', ip: '203.0.113.48', geo: '中国浙江', cc: 'CN', app: 'Steam', ts: now - 142 },
				{ host: 'static.media.cn', ip: '203.0.113.62', geo: '中国江苏', cc: 'CN', app: '', ts: now - 215 }
			],
			top_domains: [
				{ domain: 'telemetry.sample.org', count: 1420, source: 'feed', feed: '18', feed_name: 'AWAvenue CN Ads', blocked_by: 'AWAvenue CN Ads', last_ts: now - 12 },
				{ domain: 'metrics.analytics.example', count: 984, source: 'feed', feed: '20', feed_name: 'Anti-AD (CN)', blocked_by: 'Anti-AD (CN)', last_ts: now - 28 },
				{ domain: 'ads.example.com', count: 642, source: 'feed', feed: '20', feed_name: 'Anti-AD (CN)', blocked_by: 'Anti-AD (CN)', last_ts: now - 45 },
				{ domain: 'beacon.cdn.example.net', count: 318, source: 'feed', feed: '18', feed_name: 'AWAvenue CN Ads', blocked_by: 'AWAvenue CN Ads', last_ts: now - 92 }
			],
			hits: [
				{ ts: now - 12, domain: 'telemetry.sample.org', ip: '192.168.10.11', name: 'Studio-MacBook', source: 'feed', feed: '18', feed_name: 'AWAvenue CN Ads', blocked_by: 'AWAvenue CN Ads' },
				{ ts: now - 28, domain: 'metrics.analytics.example', ip: '192.168.10.12', name: 'iPhone-16-Pro', source: 'feed', feed: '20', feed_name: 'Anti-AD (CN)', blocked_by: 'Anti-AD (CN)' }
			],
			top_clients: [{ ip: '192.168.10.11', name: 'Studio-MacBook', count: 2140 }, { ip: '192.168.10.12', name: 'iPhone-16-Pro', count: 1480 }],
			series: series
		};
	}

	function buildDevApps(p) {
		var dev = findDev(p.ip, p.mac), now = NOW();
		var subset = [APPS[0], APPS[1], APPS[2], APPS[3], APPS[4]].map(function (a, idx) {
			var scale = idx === 0 ? 0.42 : (idx === 1 ? 0.26 : (idx === 2 ? 0.16 : (idx === 3 ? 0.10 : 0.06)));
			var base = Math.round((dev.direct + dev.proxy) * scale) || Math.round(a.bytes * 0.15);
			var isP = a.mode === 'proxy';
			var dn = Math.round(base * 0.86), up = base - dn;
			return {
				name: a.name, class: a.class, bytes: base, mins: 18 + (4 - idx) * 14,
				dn_bytes: dn, up_bytes: up,
				dd: isP ? 0 : dn, du: isP ? 0 : up, pd: isP ? dn : 0, pu: isP ? up : 0,
				hits: Math.round(a.hits * 0.4), active: idx < 2 && dev.online,
				last_ts: now - idx * 140, blocked: false, dscp: (dev.ip === '192.168.10.31' && idx === 0) ? 'ef' : ''
			};
		});
		var hours = [], curH = new Date().getHours();
		for (var h = 0; h < 24; h++) {
			var active = h <= curH && h >= Math.max(0, curH - 14);
			var f = active ? (0.4 + Math.sin((h + 2) / 3.2) * 0.45 + 0.35) : 0;
			var hApps = active ? subset.slice(0, (h % 3) + 2).map(function (a, i) {
				var b = Math.round((a.bytes / 16) * f * (i === 0 ? 1 : 0.55));
				return { name: a.name, bytes: b, mins: Math.max(1, Math.round(f * (14 - i * 4))), dn_bytes: Math.round(b * 0.85), up_bytes: Math.round(b * 0.15) };
			}) : [];
			var tb = hApps.reduce(function (s, x) { return s + x.bytes; }, 0);
			var tm = hApps.reduce(function (s, x) { return s + x.mins; }, 0);
			hours.push({ hour: pad2(h), total_bytes: tb, total_mins: tm, total_dn_bytes: Math.round(tb * 0.85), total_up_bytes: Math.round(tb * 0.15), apps: hApps });
		}
		var totB = subset.reduce(function (s, x) { return s + x.bytes; }, 0);
		var totM = subset.reduce(function (s, x) { return s + x.mins; }, 0);
		return {
			success: true, running: true, ip: dev.ip, mac: dev.mac, range: p.range || 'today',
			total_bytes: totB, total_mins: totM,
			total_dn_bytes: Math.round(totB * 0.86), total_up_bytes: Math.round(totB * 0.14),
			active_now: dev.online ? [subset[0].name, subset[1].name] : [],
			apps: subset, hours: hours
		};
	}

	function buildAppEndpoints(p) {
		var app = findApp(p.app), meta = APP_HOSTS[app.name] || APP_HOSTS.YouTube;
		var now = NOW(), filterIp = p.ip || '', isP = app.mode === 'proxy';
		var devList = DEVICES.slice(0, 4).filter(function (d) { return !filterIp || d.ip === filterIp; });
		if (!devList.length) devList = [findDev(filterIp, p.mac)];
		var devs = devList.map(function (d, idx) {
			var b = Math.round(app.bytes * (idx === 0 ? 0.52 : (idx === 1 ? 0.24 : (idx === 2 ? 0.15 : 0.09))));
			var dn = Math.round(b * 0.86), up = b - dn;
			return {
				ip: d.ip, mac: d.mac, name: d.host, vendor: d.vendor, bytes: b,
				dn_bytes: dn, up_bytes: up,
				dd: isP ? 0 : dn, du: isP ? 0 : up, pd: isP ? dn : 0, pu: isP ? up : 0,
				direct_bytes: isP ? 0 : b, proxy_bytes: isP ? b : 0,
				dn_bps: d.online && idx < 2 ? Math.round(d.p_dn * 0.45 + d.d_dn * 0.35) : 0,
				up_bps: d.online && idx < 2 ? Math.round(d.p_up * 0.4 + d.d_up * 0.3) : 0,
				endpoints_count: meta.hosts.length, active: d.online && idx < 2, last_ts: now - idx * 65
			};
		});
		var totB = devs.reduce(function (s, d) { return s + d.bytes; }, 0);
		var eps = meta.hosts.map(function (h, idx) {
			var b = Math.round(totB * h[2]), dn = Math.round(b * 0.87), up = b - dn;
			var hostP = h[0].indexOf('.cn') === -1 && isP;
			return {
				key: h[0], host: h[0], ips: h[1], bytes: b, dn_bytes: dn, up_bytes: up,
				dd: hostP ? 0 : dn, du: hostP ? 0 : up, pd: hostP ? dn : 0, pu: hostP ? up : 0,
				direct_bytes: hostP ? 0 : b, proxy_bytes: hostP ? b : 0,
				dn_bps: idx === 0 ? 1240000 : (idx === 1 ? 185000 : 0),
				up_bps: idx === 0 ? 142000 : (idx === 1 ? 28000 : 0),
				outbound: hostP ? meta.outbound : 'direct',
				hits: Math.round(app.hits * h[2]), dev_count: Math.max(1, devs.length - idx),
				active: idx < 2, last_ts: now - idx * 32
			};
		});
		return {
			success: true, running: true, app: app.name, app_class: meta.cls,
			total_bytes: totB, direct_bytes: isP ? 0 : totB, proxy_bytes: isP ? totB : 0,
			total_dn_bytes: Math.round(totB * 0.86), total_up_bytes: Math.round(totB * 0.14),
			dn_bps: devs.reduce(function (s, d) { return s + d.dn_bps; }, 0),
			up_bps: devs.reduce(function (s, d) { return s + d.up_bps; }, 0),
			devices: devs, endpoints: eps, sigs: meta.sigs, learned_ips: meta.learned
		};
	}

	function buildDeviceTraffic(p) {
		var dev = findDev(p.ip, p.mac), now = new Date(), curH = now.getHours();
		var avail = [], days = [], hours = [];
		for (var i = 0; i < 7; i++) {
			var dt = new Date(now.getTime() - i * 86400000), ymd = fmtYmd(dt);
			var f = 0.72 + Math.sin(i * 1.1) * 0.28 + (i === 0 ? 0.15 : 0);
			var dd = Math.round(dev.direct * 0.85 * f), du = Math.round(dev.direct * 0.15 * f);
			var pd = Math.round(dev.proxy * 0.88 * f), pu = Math.round(dev.proxy * 0.12 * f);
			avail.push(ymd);
			days.push({ day: ymd, dd: dd, du: du, pd: pd, pu: pu, direct: dd + du, proxy: pd + pu, dn: dd + pd, up: du + pu, total: dd + du + pd + pu });
			if (i === 0) {
				for (var h = 0; h <= curH; h++) {
					var hf = (0.35 + Math.sin((h + 1) / 3) * 0.45 + 0.3) / Math.max(1, curH);
					var hdd = Math.round(dd * hf), hdu = Math.round(du * hf), hpd = Math.round(pd * hf), hpu = Math.round(pu * hf);
					hours.push({ day: ymd, hour: pad2(h), dd: hdd, du: hdu, pd: hpd, pu: hpu, direct: hdd + hdu, proxy: hpd + hpu, dn: hdd + hpd, up: hdu + hpu, total: hdd + hdu + hpd + hpu });
				}
			}
		}
		return { success: true, running: true, ip: dev.ip, today: fmtYmd(now), now_hour: pad2(curH), available_days: avail, days: days, hours: hours };
	}

	function buildSnapshotSlice(p) {
		var ts = Number(p.ts) || NOW();
		var winSec = Number(p.window_sec) || 30;
		var now = NOW();
		var clients = [
			{
				ip: '192.168.10.20', name: 'Apple-TV-4K', dn_bps: 6915000, up_bps: 130000, total_bps: 7045000,
				direct_bps: 107000, proxy_bps: 6938000, bytes: 422700000,
				apps: [
					{ app: 'YouTube', class: 'streaming', dn_bps: 6820000, up_bps: 118000, total_bps: 6938000, bytes: 416280000, direct_bps: 0, proxy_bps: 6938000, is_direct: false, is_proxy: true },
					{ app: 'Apple', class: 'system', dn_bps: 95000, up_bps: 12000, total_bps: 107000, bytes: 6420000, direct_bps: 107000, proxy_bps: 0, is_direct: true, is_proxy: false }
				]
			},
			{
				ip: '192.168.10.11', name: 'Studio-MacBook', dn_bps: 2140000, up_bps: 420000, total_bps: 2560000,
				direct_bps: 720000, proxy_bps: 1840000, bytes: 153600000,
				apps: [
					{ app: 'GitHub', class: 'dev', dn_bps: 920000, up_bps: 240000, total_bps: 1160000, bytes: 69600000, direct_bps: 0, proxy_bps: 1160000, is_direct: false, is_proxy: true },
					{ app: 'ChatGPT', class: 'ai', dn_bps: 610000, up_bps: 70000, total_bps: 680000, bytes: 40800000, direct_bps: 0, proxy_bps: 680000, is_direct: false, is_proxy: true },
					{ app: 'Apple', class: 'system', dn_bps: 610000, up_bps: 110000, total_bps: 720000, bytes: 43200000, direct_bps: 720000, proxy_bps: 0, is_direct: true, is_proxy: false }
				]
			},
			{
				ip: '192.168.10.12', name: 'iPhone-16-Pro', dn_bps: 540000, up_bps: 120000, total_bps: 660000,
				direct_bps: 394000, proxy_bps: 266000, bytes: 39600000,
				apps: [
					{ app: '微信', class: 'social', dn_bps: 310000, up_bps: 84000, total_bps: 394000, bytes: 23640000, direct_bps: 394000, proxy_bps: 0, is_direct: true, is_proxy: false },
					{ app: 'Google', class: 'search', dn_bps: 230000, up_bps: 36000, total_bps: 266000, bytes: 15960000, direct_bps: 0, proxy_bps: 266000, is_direct: false, is_proxy: true }
				]
			}
		];
		var flows = [
			{ src_ip: '192.168.10.20', app: 'YouTube', target: 'rr1.example-video.net:443', route: 'Video · Singapore 01', is_direct: false, is_final: false, dn_bps: 6820000, up_bps: 118000, bytes: 416280000 },
			{ src_ip: '192.168.10.20', app: 'Apple', target: 'icloud.example.cn:443', route: 'direct', is_direct: true, is_final: false, dn_bps: 95000, up_bps: 12000, bytes: 6420000 },
			{ src_ip: '192.168.10.11', app: 'GitHub', target: 'api.github.com:443', route: 'Dev · Tokyo 01', is_direct: false, is_final: false, dn_bps: 920000, up_bps: 240000, bytes: 69600000 },
			{ src_ip: '192.168.10.11', app: 'ChatGPT', target: 'chatgpt.example.com:443', route: 'AI · Los Angeles 01', is_direct: false, is_final: false, dn_bps: 610000, up_bps: 70000, bytes: 40800000 },
			{ src_ip: '192.168.10.11', app: 'Apple', target: 'updates.example-apple.cn:443', route: 'direct', is_direct: true, is_final: false, dn_bps: 610000, up_bps: 110000, bytes: 43200000 },
			{ src_ip: '192.168.10.12', app: '微信', target: 'res.wx.example.cn:443', route: 'direct', is_direct: true, is_final: false, dn_bps: 310000, up_bps: 84000, bytes: 23640000 },
			{ src_ip: '192.168.10.12', app: 'Google', target: 'www.google.example.com:443', route: 'Dev · Tokyo 01', is_direct: false, is_final: false, dn_bps: 230000, up_bps: 36000, bytes: 15960000 }
		];
		var dns = [
			{ domain: 'rr1.example-video.net', qtype: 'A', status: 'ok', client_name: 'Apple-TV-4K', client_ip: '192.168.10.20', ts: ts - 6 },
			{ domain: 'telemetry.sample.org', qtype: 'AAAA', status: 'blocked', client_name: 'Studio-MacBook', client_ip: '192.168.10.11', ts: ts - 12 },
			{ domain: 'api.github.com', qtype: 'A', status: 'ok', client_name: 'Studio-MacBook', client_ip: '192.168.10.11', ts: ts - 18 },
			{ domain: 'metrics.analytics.example', qtype: 'A', status: 'blocked', client_name: 'iPhone-16-Pro', client_ip: '192.168.10.12', ts: ts - 24 },
			{ domain: 'legacy.internal.test', qtype: 'A', status: 'nxdomain', client_name: 'Home-NAS', client_ip: '192.168.10.25', ts: ts - 28 }
		];
		return {
			success: true, running: true, source: 'minute_ring_1m',
			requested_ts: ts, frame_ts: ts, window_sec: winSec,
			retention: { minute_hours: 24, minute_oldest_ts: now - 86400, archive_days: 7, archive_oldest_ts: now - 7 * 86400, snapshot_oldest_ts: now - 180 },
			latency: { wan_ms: 14.2, dns_ms: 7.4, proxy_ms: 48.6, loss_pct: 0.0 },
			total_clients: clients.length, total_apps: 6, total_flows: flows.length, total_dns: dns.length,
			clients: clients, flows: flows, dns: dns
		};
	}

	function buildDnsLog(p) {
		var now = NOW();
		var all = [
			{ ts: now - 8, client_name: 'Studio-MacBook', client_ip: '192.168.10.11', domain: 'telemetry.sample.org', qtype: 'A', status: 'blocked', source: 'feed', rcode: 'NXDOMAIN', answers: [] },
			{ ts: now - 19, client_name: 'Apple-TV-4K', client_ip: '192.168.10.20', domain: 'rr1.example-video.net', qtype: 'A', status: 'allowed', source: 'upstream', rcode: 'NOERROR', answers: ['198.51.100.21'] },
			{ ts: now - 31, client_name: 'iPhone-16-Pro', client_ip: '192.168.10.12', domain: 'metrics.analytics.example', qtype: 'AAAA', status: 'blocked', source: 'feed', rcode: 'NXDOMAIN', answers: [] },
			{ ts: now - 47, client_name: 'Studio-MacBook', client_ip: '192.168.10.11', domain: 'api.github.com', qtype: 'A', status: 'allowed', source: 'upstream', rcode: 'NOERROR', answers: ['198.51.100.34'] },
			{ ts: now - 63, client_name: 'Home-NAS', client_ip: '192.168.10.25', domain: 'legacy.internal.test', qtype: 'A', status: 'nxdomain', source: 'dnsmasq', rcode: 'NXDOMAIN', answers: [] },
			{ ts: now - 84, client_name: 'PS5-Console', client_ip: '192.168.10.31', domain: 'dl.steam.example.cn', qtype: 'A', status: 'allowed', source: 'upstream', rcode: 'NOERROR', answers: ['203.0.113.48'] },
			{ ts: now - 112, client_name: 'iPhone-16-Pro', client_ip: '192.168.10.12', domain: 'ads.example.com', qtype: 'A', status: 'blocked', source: 'feed', rcode: 'NXDOMAIN', answers: [] },
			{ ts: now - 140, client_name: 'HomePod-Mini', client_ip: '192.168.10.55', domain: 'time.example.cn', qtype: 'A', status: 'allowed', source: 'cache', rcode: 'NOERROR', answers: ['203.0.113.123'] }
		];
		var q = String(p.q || '').trim().toLowerCase(), cli = String(p.client || '').trim(), st = String(p.status || '').trim().toLowerCase(), qt = String(p.qtype || '').trim().toUpperCase();
		var filtered = all.filter(function (e) {
			if (q && (e.domain + ' ' + e.client_name + ' ' + e.client_ip).toLowerCase().indexOf(q) === -1) return false;
			if (cli && e.client_ip !== cli && e.client_name !== cli) return false;
			if (st && e.status !== st) return false;
			if (qt && e.qtype !== qt) return false;
			return true;
		});
		var off = Number(p.offset) || 0, lim = Number(p.limit) || 50;
		return {
			success: true, running: true, entries: filtered.slice(off, off + lim),
			total: all.length, matched: filtered.length, offset: off, limit: lim, max_rows: 2000,
			stats: { blocked: 3, allowed: 4, nxdomain: 1, error: 0 }
		};
	}

	function buildFlowLog(p) {
		var now = NOW();
		var all = [
			{ ts: now - 10, start_ts: now - 148, client_name: 'Apple-TV-4K', client_ip: '192.168.10.20', domain: 'rr1.example-video.net', dst_ip: '198.51.100.21', dst_port: 443, proto: 'tcp', app: 'YouTube', mode: 'proxy', outbound: 'Video', node: 'Singapore 01', dn: 278000000, up: 6000000, bytes: 284000000 },
			{ ts: now - 24, start_ts: now - 92, client_name: 'Studio-MacBook', client_ip: '192.168.10.11', domain: 'api.github.com', dst_ip: '198.51.100.34', dst_port: 443, proto: 'tcp', app: 'GitHub', mode: 'proxy', outbound: 'Dev', node: 'Tokyo 01', dn: 34200000, up: 8600000, bytes: 42800000 },
			{ ts: now - 41, start_ts: now - 76, client_name: 'iPhone-16-Pro', client_ip: '192.168.10.12', domain: 'res.wx.example.cn', dst_ip: '203.0.113.88', dst_port: 443, proto: 'tcp', app: '微信', mode: 'direct', outbound: 'direct', node: '', dn: 15200000, up: 4200000, bytes: 19400000 },
			{ ts: now - 58, start_ts: now - 190, client_name: 'PS5-Console', client_ip: '192.168.10.31', domain: 'dl.steam.example.cn', dst_ip: '203.0.113.48', dst_port: 443, proto: 'tcp', app: 'Steam', mode: 'direct', outbound: 'direct', node: '', dn: 48200000, up: 1800000, bytes: 50000000 },
			{ ts: now - 77, start_ts: now - 130, client_name: 'Studio-MacBook', client_ip: '192.168.10.11', domain: 'chatgpt.example.com', dst_ip: '198.51.100.60', dst_port: 443, proto: 'tcp', app: 'ChatGPT', mode: 'proxy', outbound: 'AI', node: 'Los Angeles 01', dn: 12400000, up: 2900000, bytes: 15300000 },
			{ ts: now - 115, start_ts: now - 170, client_name: 'Home-NAS', client_ip: '192.168.10.25', domain: 'updates.example-apple.cn', dst_ip: '203.0.113.34', dst_port: 443, proto: 'tcp', app: 'Apple', mode: 'direct', outbound: 'direct', node: '', dn: 84000000, up: 6400000, bytes: 90400000 }
		];
		var q = String(p.q || '').trim().toLowerCase(), cli = String(p.client || '').trim(), mode = String(p.mode || '').trim().toLowerCase(), app = String(p.app || '').trim().toLowerCase();
		var filtered = all.filter(function (e) {
			if (q && (e.domain + ' ' + e.dst_ip + ' ' + e.client_name + ' ' + e.client_ip + ' ' + e.app).toLowerCase().indexOf(q) === -1) return false;
			if (cli && e.client_ip !== cli && e.client_name !== cli) return false;
			if (mode && e.mode !== mode) return false;
			if (app && e.app.toLowerCase() !== app) return false;
			return true;
		});
		var off = Number(p.offset) || 0, lim = Number(p.limit) || 50;
		return {
			success: true, running: true, entries: filtered.slice(off, off + lim),
			total: all.length, matched: filtered.length, offset: off, limit: lim, max_rows: 2000,
			stats: { proxy: 3, direct: 3, total_bytes: all.reduce(function (s, x) { return s + x.bytes; }, 0) }
		};
	}

	window.__ZORA_DEMO_RPC__ = function (method, params) {
		var p = params || {};
		switch (method) {
			case 'capabilities': return buildCapabilities();
			case 'syshealth': return buildSysHealth();
			case 'status': return buildDashboard();
			case 'dashboard': return buildDashboard();
			case 'list': return buildDevices();
			case 'modules_snapshot':
				var pm = buildProxyMap(), dt = buildDeviceTimeline(), wp = buildWanPulse(), lf = buildLiveFlows(), dr = buildDomainHits();
				return {
					success: true, running: true,
					modules: {
						live_flows: lf, liveflows: lf, proxy_map: pm, proxymap: pm,
						device_timeline: dt, devicetimeline: dt, wan_pulse: wp, dns_radar: dr,
						proxy_ledger: { success: true, running: true, range: 'today', total_bytes: 10527000000, nodes: pm.nodes },
						ingress_radar: { success: true, running: true, blocked_count: 142, pending_count: 2, items: [{ ip: '198.51.100.200', reason: 'SSH brute force', hits: 84, cc: 'XX' }] },
						autodirect: buildAutoDirect(),
						groups_curfew: { success: true, running: true, groups: GROUPS }
					}
				};
			case 'trafficlive': return buildTrafficLive();
			case 'trafficseries': return { success: true, running: true, span: p.span || '3m', resolution: '1s', points: RING.slice(), series: RING.slice() };
			case 'snapshotslice': return buildSnapshotSlice(p);
			case 'proxymap': return buildProxyMap();
			case 'proxyledger': return { success: true, running: true, range: p.range || 'today', total_bytes: 10527000000, nodes: buildProxyMap().nodes };
			case 'devicetimeline': return buildDeviceTimeline();
			case 'devicetraffic': return buildDeviceTraffic(p);
			case 'trend': return buildTrend();
			case 'wanpulse': return buildWanPulse();
			case 'wanpulseseries': return buildWanPulse();
			case 'liveflows': return buildLiveFlows();
			case 'flows': return buildLiveFlows();
			case 'appstats': return { success: true, running: true, range: p.range || 'today', apps: APPS, total: APPS.reduce(function (a, b) { return a + b.bytes; }, 0), avail_days: [fmtYmd(new Date()), fmtYmd(new Date(Date.now() - 86400000))] };
			case 'applist': return { success: true, running: true, apps: APPS };
			case 'devapps': return buildDevApps(p);
			case 'appendpoints': return buildAppEndpoints(p);
			case 'dnsradar': return buildDomainHits();
			case 'domainhits': return buildDomainHits();
			case 'dnslog': return buildDnsLog(p);
			case 'flowlog': return buildFlowLog(p);
			case 'domainlist':
				var q = String(p.q || '').trim().toLowerCase();
				var items = BLOCKED_DOMAINS.filter(function (d) { return !q || d.indexOf(q) !== -1; }).map(function (d) { return { domain: d, source: 'feed', feed: '20' }; });
				return { success: true, running: true, enabled: true, count: 113068, total: 113068, matched: q ? items.length : 113068, truncated: !q, max_domains: 150000, allow: ALLOW_DOMAINS, allow_count: ALLOW_DOMAINS.length, items: items };
			case 'adguardstatus': return { success: true, running: true, enabled: true, feature_enabled: true, count: 113068, max_domains: 150000, paused: false, paused_until: 0, topology: { mode: 'honk_behind_dnsmasq', rule_mode: 'suffix' } };
			case 'grouplist': return { success: true, running: true, groups: GROUPS };
			case 'schedlist': return { success: true, running: true, schedules: [{ id: 's1', name: 'Weekday Night', days: [1, 2, 3, 4, 5], start: '00:30', stop: '06:30', enabled: true, mode: 'weekly', is_template: true }], rules: [{ id: 's1', name: 'Weekday Night', days: [1, 2, 3, 4, 5], start: '00:30', stop: '06:30', enabled: true, mode: 'weekly', is_template: true }] };
			case 'portlist': return { success: true, running: true, rules: [{ id: 'p1', mac: '02:11:22:33:44:08', proto: 'udp', port: '123', note: 'NTP allow', enabled: true }, { id: 'p2', mac: '02:11:22:33:44:05', proto: 'udp', port: '3074', note: 'PSN voice', enabled: true }] };
			case 'portpresets': return { success: true, running: true, presets: [] };
			case 'qoslist': return { success: true, running: true, rules: QOS_RULES, levels: { ef: '1:11', cs5: '1:11', cs4: '1:12', af41: '1:12', cs0: '1:13', af11: '1:14', cs2: '1:14', cs1: '1:15' } };
			case 'tagview': return buildTagView();
			case 'gameqosget': return { success: true, running: true, enabled: true, devices: [{ ip: '192.168.10.31', mode: 'and', max_len: 400, extra_ports: '10000-65535' }] };
			case 'ingressradar': return { success: true, running: true, blocked_count: 142, pending_count: 2, items: [{ ip: '198.51.100.200', reason: 'SSH brute force', hits: 84, cc: 'XX' }] };
			case 'iplist': return { success: true, running: true, count: 2, ips: [{ ip: '198.51.100.200', note: 'SSH brute force (demo)', source: 'auto', cc: 'XX', drop_packets: 84 }, { ip: '198.51.100.201', note: 'Port scan (demo)', source: 'auto', cc: 'XX', drop_packets: 36 }] };
			case 'blockaudit': return { success: true, running: true, items: [{ ts: NOW() - 180, action: 'block', ip: '198.51.100.200', reason: 'SSH brute force (5 fails/10m)' }, { ts: NOW() - 940, action: 'block', ip: '198.51.100.201', reason: 'Port scan threshold' }] };
			case 'loglist': return { success: true, running: true, logs: [{ ts: NOW() - 120, kind: 'ssh', result: 'failure', ip: '198.51.100.200', user: 'root', detail: 'demo event' }, { ts: NOW() - 620, kind: 'luci', result: 'success', ip: '192.168.10.11', user: 'root', detail: 'demo login' }, { ts: NOW() - 1840, kind: 'ssh', result: 'failure', ip: '198.51.100.201', user: 'admin', detail: 'invalid key' }] };
			case 'autodirectview': return buildAutoDirect();
			case 'autodirectact':
				if (p.action === 'probe_one') return { success: true, running: true, probe: { ok: true, tls_s: 0.42, code: 200, host: p.target, grade: 'good' } };
				AUTODIRECT_FOUND = AUTODIRECT_FOUND.filter(function (x) { return x.domain !== p.target; });
				AUTODIRECT_PRIORITIES = AUTODIRECT_PRIORITIES.filter(function (x) { return x !== p.target; });
				return { success: true, running: true };
			case 'prefsget': return { success: true, prefs: Object.assign({}, PREFS) };
			case 'prefsset':
				try { Object.assign(PREFS, typeof p.payload === 'string' ? JSON.parse(p.payload) : (p.payload || {})); } catch (_e) {}
				return { success: true };
			case 'featuresget': return { success: true, features: Object.assign({}, FEATURES) };
			case 'selfcheck': return { success: true, ok: true, running: true, checks: [{ id: 'demo', ok: true, msg: 'Demo mode active' }] };
			case 'updatecheck': return { success: true, current: '4.2.0', latest: '4.2.0', has_update: false };
			case 'updatestatus': return { success: true, state: 'idle' };
			case 'wgget': return { success: true, running: true, enabled: true, listen_port: 51820, address: '10.66.0.1/24', peers: [{ name: 'Demo-Laptop', pubkey: 'DEMO_PUBKEY_PLACEHOLDER', allowed_ips: '10.66.0.2/32', online: true }] };
			case 'tunnelsget': return { success: true, running: true, tunnels: [{ id: 'wg-home', name: 'wg-home', kind: 'wireguard', online: true, peers: 1 }] };
			case 'feedlist': return { success: true, running: true, feeds: [{ id: 18, name: 'AWAvenue CN Ads', kind: 'domain', enabled: true, last_count: 867 }, { id: 20, name: 'Anti-AD (CN)', kind: 'domain', enabled: true, last_count: 112201 }] };
			case 'feedpresets': return { success: true, presets: [] };
			case 'geoipstatus': return { success: true, ready: true, version: 'demo' };
			case 'storagestatus': return { success: true, running: true, items: [] };
			case 'evloglist': return { success: true, running: true, events: [{ ts: NOW() - 60, level: 'info', source: 'demo', msg: 'Interactive static demo running in browser memory.' }, { ts: NOW() - 240, level: 'info', source: 'autodirect', msg: 'Probed 3 fallback candidates (demo).' }, { ts: NOW() - 780, level: 'warn', source: 'guard', msg: 'Auto-blocked 198.51.100.200 after 5 SSH failures (demo).' }] };
			case 'wllist': return { success: true, items: [] };
			case 'knownlist': return { success: true, known: DEVICES.map(function (d) { return d.mac; }), pending: [] };
			case 'proxylist': return { success: true, proxies: [] };
			case 'autoget': return { success: true, enabled: true, threshold: 5, window: 600, ttl: 86400 };
			case 'notifyget': return { success: true, channels: [], events: {} };
			case 'alertcfgget': return { success: true, config: {} };
			case 'customiconsget': return { success: true, icons: {} };
			case 'ipv6get': return { success: true, enabled: true };
			case 'wallpaperget': return { success: true, mode: 'solid' };
			case 'curfew':
				GROUPS.forEach(function (g) { if (String(g.id) === String(p.id)) g.blocked = Number(p.minutes) !== -1; });
				return { success: true };
			case 'block':
				DEVICES.forEach(function (d) { if (d.mac === p.mac) d.blocked = true; });
				return { success: true };
			case 'unblock':
				DEVICES.forEach(function (d) { if (d.mac === p.mac) d.blocked = false; });
				return { success: true };
			case 'rename':
				DEVICES.forEach(function (d) { if (d.mac === p.mac && p.name) d.host = String(p.name); });
				return { success: true };
			default:
				return { success: true, running: true, demo: true };
		}
	};
})();
