/*
 * Purely synthetic, desensitized mock data + in-memory RPC dispatcher for
 * the Zora Cloudflare Pages interactive demo. Zero real router data.
 */
(function () {
	'use strict';

	var NOW = function () { return Math.floor(Date.now() / 1000); };
	var START_TS = NOW() - 86400 * 6 - 3600 * 5 - 1240;

	var DEVICES = [
		{ mac: '02:11:22:33:44:01', ip: '192.168.10.11', host: 'Studio-MacBook', vendor: 'Apple', device_type: 'laptop', icon: 'laptop', online: true, trusted: true, blocked: false, group: 'Work', d_dn: 1840000, d_up: 320000, p_dn: 4120000, p_up: 610000, direct: 642000000, proxy: 1200000000 },
		{ mac: '02:11:22:33:44:02', ip: '192.168.10.12', host: 'iPhone-16-Pro', vendor: 'Apple', device_type: 'phone', icon: 'phone', online: true, trusted: true, blocked: false, group: 'Family', d_dn: 420000, d_up: 85000, p_down: 0, p_dn: 1290000, p_up: 145000, direct: 318000000, proxy: 606000000 },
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
		{ name: 'YouTube', app: 'YouTube', icon: 'youtube', bytes: 4820000000, mode: 'proxy', direct: 0, proxy: 4820000000, hits: 1240 },
		{ name: 'Apple', app: 'Apple', icon: 'apple', bytes: 2910000000, mode: 'direct', direct: 2910000000, proxy: 0, hits: 890 },
		{ name: 'GitHub', app: 'GitHub', icon: 'github', bytes: 1640000000, mode: 'proxy', direct: 0, proxy: 1640000000, hits: 512 },
		{ name: '微信', app: '微信', icon: 'wechat', bytes: 1120000000, mode: 'direct', direct: 1120000000, proxy: 0, hits: 1980 },
		{ name: 'ChatGPT', app: 'ChatGPT', icon: 'openai', bytes: 685000000, mode: 'proxy', direct: 0, proxy: 685000000, hits: 320 },
		{ name: 'Bilibili', app: 'Bilibili', icon: 'bilibili', bytes: 612000000, mode: 'direct', direct: 612000000, proxy: 0, hits: 410 },
		{ name: 'Google', app: 'Google', icon: 'google', bytes: 498000000, mode: 'proxy', direct: 0, proxy: 498000000, hits: 640 },
		{ name: 'Steam', app: 'Steam', icon: 'steam', bytes: 324000000, mode: 'direct', direct: 324000000, proxy: 0, hits: 94 }
	];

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
		{ domain: 'updates.sample.io', bytes: 412000, hits: 3, in_priority: true }
	];
	var QOS_RULES = [
		{ id: '1', ip: '192.168.10.31', app: 'PS5-Console', dscp: 'ef', active_now: true, packets: 84210, bytes: 18420000 },
		{ id: '2', ip: '192.168.10.11', app: 'Zoom', dscp: 'cs4', active_now: true, packets: 12450, bytes: 9640000 }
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

	function buildCapabilities() {
		return {
			success: true, running: true,
			proxy_engine: 'honk', proxy_label: 'Honk', proxy_active: true,
			autodirect: true, dns_learn: true, domain_log: true,
			qosmate: true, wg_home: true, lucky: true, tunnels: true,
			mem_mb: 2048, mem_total_mb: 2048, recommend_full: false,
			features: Object.assign({}, FEATURES),
			ebpf: { active: true, attached: true, dns_cache_entries: 428 }
		};
	}

	function buildSysHealth() {
		var now = NOW();
		var cpu = 12 + Math.round(Math.random() * 6);
		var memUsed = 384, memTotal = 2048;
		return {
			success: true, running: true,
			system: {
				cpu_pct: cpu, load1: 0.42, load5: 0.38, load15: 0.31,
				uptime_s: now - START_TS, uptime_sec: now - START_TS, oom_count: 0, cpu_cores: 4, temp_c: 44
			},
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
				wan_isp: 'China Telecom',
				wan_latency_ms: 14,
				wan_latency: { cn_ms: 14, intl_ms: 76, dns_ms: 8 },
				lan_dev: 'br-lan', lan_phys: 'eth0', lan_ip: '192.168.10.1',
				dnssec_proxy: true,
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
			schedules: 1, schedules_active: 0, groups: GROUPS.length, ports: 0, channels: 2,
			auto_enabled: true, threshold: 5, window: 600, ttl: 86400,
			health_ok: true, health_failing: 0,
			trusted: DEVICES.length, pending: 0,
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
		var totDirect = sum.direct_dn + sum.direct_up;
		var totProxy = sum.proxy_dn + sum.proxy_up;
		return {
			success: true, running: true, range: 'today',
			proxy_active: true,
			summary: {
				ts: cur.ts,
				direct_dn_bps: cur.direct_dn, direct_up_bps: cur.direct_up,
				proxy_dn_bps: cur.proxy_dn, proxy_up_bps: cur.proxy_up,
				dn_bps: cur.direct_dn + cur.proxy_dn, up_bps: cur.direct_up + cur.proxy_up
			},
			current: cur,
			now: cur,
			totals: Object.assign({}, sum, { direct: totDirect, proxy: totProxy, total: totDirect + totProxy }),
			devices: buildDevices().devices,
			points: RING.slice(-90),
			series: RING.slice(),
			ring: RING.slice()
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
			return {
				cc: n.cc, name: n.country, lat: n.lat, lon: n.lon,
				node_count: 1, active_flows: n.active_flows,
				min_latency_ms: n.rtt_ms, min_rtt_ms: n.rtt_ms,
				total_bytes: n.bytes_total, bytes_total: n.bytes_total,
				top_hosts: hosts, top_domains: hosts, members: [n]
			};
		});
		return {
			success: true, running: true, engine: 'honk', engine_label: 'Honk', proxy_mode: 'honk',
			proxy_active: true, active_proxy_flows: 51, active_direct_flows: 18,
			total_proxy_bytes: 10527000000,
			hub: { cc: 'CN', name: 'Shanghai', lat: 31.23, lon: 121.47 },
			egress_nodes: nodes, egress_regions: regions,
			nodes: nodes, regions: regions,
			group_now: { Final: 'Singapore 01', Video: 'Singapore 01', Dev: 'Tokyo 01', AI: 'Los Angeles 01' },
			direct_egress: {
				active_flows: 18, cn_ms: 14,
				regions: [{ cc: 'CN', name: '中国大陆', active_flows: 18, sample_hosts: ['cdn.example.cn', 'update.example.com'] }]
			},
			ingresses: [], trusted_proxies: []
		};
	}

	function buildTrend() {
		var now = NOW();
		var hours = [];
		var baseH = Math.floor(now / 3600) * 3600 - 23 * 3600;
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
		var now = NOW();
		return {
			success: true, running: true,
			flows: [
				{ id: 'f1', ts: now, client_ip: '192.168.10.20', client_name: 'Apple-TV-4K', domain: 'rr1.example-video.net', dst_ip: '198.51.100.21', dst_port: 443, proto: 'tcp', app: 'YouTube', mode: 'proxy', outbound: 'Video', node: 'Singapore 01', down_bps: 6820000, up_bps: 118000, bytes: 284000000 },
				{ id: 'f2', ts: now, client_ip: '192.168.10.11', client_name: 'Studio-MacBook', domain: 'api.github.com', dst_ip: '198.51.100.34', dst_port: 443, proto: 'tcp', app: 'GitHub', mode: 'proxy', outbound: 'Dev', node: 'Tokyo 01', down_bps: 920000, up_bps: 240000, bytes: 42800000 },
				{ id: 'f3', ts: now, client_ip: '192.168.10.12', client_name: 'iPhone-16-Pro', domain: 'res.wx.example.cn', dst_ip: '203.0.113.88', dst_port: 443, proto: 'tcp', app: '微信', mode: 'direct', outbound: 'direct', down_bps: 310000, up_bps: 84000, bytes: 19400000 },
				{ id: 'f4', ts: now, client_ip: '192.168.10.31', client_name: 'PS5-Console', domain: '', dst_ip: '203.0.113.99', dst_port: 3478, proto: 'udp', app: 'Steam', mode: 'direct', outbound: 'direct', down_bps: 120000, up_bps: 64000, bytes: 12600000 }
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
			marked_total: 4,
			marked_flows: [
				{ dscp_name: 'ef', proto: 'udp', src: '192.168.10.31', dst: '203.0.113.99', dport: 3074, bytes: 4210000 },
				{ dscp_name: 'cs4', proto: 'udp', src: '192.168.10.11', dst: '198.51.100.77', dport: 8801, domain: 'meet.example.com', bytes: 2840000 },
				{ dscp_name: 'af41', proto: 'udp', src: '192.168.10.11', dst: '203.0.113.15', dport: 3478, bytes: 1240000 },
				{ dscp_name: 'cs1', proto: 'tcp', src: '192.168.10.25', dst: '198.51.100.88', dport: 22, bytes: 980000 }
			],
			rules: QOS_RULES
		};
	}

	function buildDomainHits() {
		var now = NOW();
		return {
			success: true, running: true, enabled: true, feature_enabled: true, count: 4286, range: '24h',
			top_domains: [
				{ domain: 'telemetry.sample.org', count: 1420, source: 'feed', feed: '18', feed_name: 'AWAvenue CN Ads', blocked_by: 'AWAvenue CN Ads', last_ts: now - 12 },
				{ domain: 'metrics.analytics.example', count: 984, source: 'feed', feed: '20', feed_name: 'Anti-AD (CN)', blocked_by: 'Anti-AD (CN)', last_ts: now - 28 },
				{ domain: 'ads.example.com', count: 642, source: 'feed', feed: '20', feed_name: 'Anti-AD (CN)', blocked_by: 'Anti-AD (CN)', last_ts: now - 45 },
				{ domain: 'beacon.cdn.example.net', count: 318, source: 'feed', feed: '18', feed_name: 'AWAvenue CN Ads', blocked_by: 'AWAvenue CN Ads', last_ts: now - 92 }
			],
			hits: [
				{ ts: now - 12, domain: 'telemetry.sample.org', ip: '192.168.10.11', source: 'feed', feed: '18', feed_name: 'AWAvenue CN Ads', blocked_by: 'AWAvenue CN Ads' },
				{ ts: now - 28, domain: 'metrics.analytics.example', ip: '192.168.10.12', source: 'feed', feed: '20', feed_name: 'Anti-AD (CN)', blocked_by: 'Anti-AD (CN)' }
			],
			top_clients: [{ ip: '192.168.10.11', count: 2140 }, { ip: '192.168.10.12', count: 1480 }],
			series: []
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
				var ad = { success: true, running: true, enabled: true, run_hour: 2, members_count: 12, found_count: AUTODIRECT_FOUND.length, queued_count: 2, found: AUTODIRECT_FOUND, members: [], exclude: ['example-bank.com'], groups: ['direct', 'Final', 'AI', 'Dev', 'Video', 'Social'] };
				var gc = { success: true, running: true, groups: GROUPS };
				return {
					success: true, running: true,
					modules: {
						live_flows: lf, liveflows: lf,
						proxy_map: pm, proxymap: pm,
						device_timeline: dt, devicetimeline: dt,
						wan_pulse: wp, dns_radar: dr,
						proxy_ledger: { success: true, running: true, range: 'today', total_bytes: 10527000000, nodes: pm.nodes },
						ingress_radar: { success: true, running: true, blocked_count: 142, pending_count: 0, items: [] },
						autodirect: ad, groups_curfew: gc
					}
				};
			case 'trafficlive': return buildTrafficLive();
			case 'trafficseries': return { success: true, running: true, span: p.span || '3m', resolution: '1s', points: RING.slice(), series: RING.slice() };
			case 'proxymap': return buildProxyMap();
			case 'proxyledger': return { success: true, running: true, range: p.range || 'today', total_bytes: 10527000000, nodes: buildProxyMap().nodes };
			case 'devicetimeline': return buildDeviceTimeline();
			case 'trend': return buildTrend();
			case 'wanpulse': return buildWanPulse();
			case 'wanpulseseries': return buildWanPulse();
			case 'liveflows': return buildLiveFlows();
			case 'flows': return buildLiveFlows();
			case 'appstats': return { success: true, running: true, range: p.range || 'today', apps: APPS, total: APPS.reduce(function (a, b) { return a + b.bytes; }, 0), avail_days: [] };
			case 'applist': return { success: true, running: true, apps: APPS };
			case 'devapps': return { success: true, running: true, apps: APPS.slice(0, 5) };
			case 'appendpoints': return { success: true, running: true, app: p.app || '', endpoints: [{ domain: 'api.example.com', bytes: 42000000 }, { domain: 'cdn.example.net', bytes: 18500000 }] };
			case 'dnsradar': return buildDomainHits();
			case 'domainhits': return buildDomainHits();
			case 'domainlist':
				var q = String(p.q || '').trim().toLowerCase();
				var items = BLOCKED_DOMAINS.filter(function (d) { return !q || d.indexOf(q) !== -1; }).map(function (d) { return { domain: d, source: 'feed', feed: '20' }; });
				return { success: true, running: true, enabled: true, count: 113068, total: 113068, matched: q ? items.length : 113068, truncated: !q, max_domains: 150000, allow: ALLOW_DOMAINS, allow_count: ALLOW_DOMAINS.length, items: items };
			case 'adguardstatus': return { success: true, running: true, enabled: true, feature_enabled: true, count: 113068, max_domains: 150000, paused: false, paused_until: 0, topology: { mode: 'honk_behind_dnsmasq', rule_mode: 'suffix' } };
			case 'grouplist': return { success: true, running: true, groups: GROUPS };
			case 'schedlist': return { success: true, running: true, schedules: [] };
			case 'portlist': return { success: true, running: true, rules: [] };
			case 'portpresets': return { success: true, running: true, presets: [] };
			case 'qoslist': return { success: true, running: true, rules: QOS_RULES, levels: { ef: '1:11', cs5: '1:11', cs4: '1:12', af41: '1:12', cs0: '1:13', af11: '1:14', cs2: '1:14', cs1: '1:15' } };
			case 'tagview': return buildTagView();
			case 'gameqosget': return { success: true, running: true, enabled: true, devices: [{ ip: '192.168.10.31', mode: 'and', max_len: 400, extra_ports: '10000-65535' }] };
			case 'ingressradar': return { success: true, running: true, blocked_count: 142, pending_count: 0, items: [] };
			case 'iplist': return { success: true, running: true, count: 2, ips: [{ ip: '198.51.100.200', note: 'SSH brute force (demo)', source: 'auto', cc: 'XX', drop_packets: 84 }] };
			case 'blockaudit': return { success: true, running: true, items: [] };
			case 'loglist': return { success: true, running: true, logs: [{ ts: NOW() - 120, kind: 'ssh', result: 'failure', ip: '198.51.100.200', user: 'root', detail: 'demo event' }] };
			case 'autodirectview': return { success: true, running: true, enabled: true, run_hour: 2, members_count: 12, found_count: AUTODIRECT_FOUND.length, queued_count: 2, found: AUTODIRECT_FOUND, members: [], exclude: ['example-bank.com'], groups: ['direct', 'Final', 'AI', 'Dev', 'Video', 'Social'] };
			case 'autodirectact':
				if (p.action === 'probe_one') return { success: true, running: true, probe: { ok: true, tls_s: 0.42, code: 200, host: p.target, grade: 'good' } };
				AUTODIRECT_FOUND = AUTODIRECT_FOUND.filter(function (x) { return x.domain !== p.target; });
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
			case 'tunnelsget': return { success: true, running: true, tunnels: [] };
			case 'feedlist': return { success: true, running: true, feeds: [{ id: 18, name: 'AWAvenue CN Ads', kind: 'domain', enabled: true, last_count: 867 }, { id: 20, name: 'Anti-AD (CN)', kind: 'domain', enabled: true, last_count: 112201 }] };
			case 'feedpresets': return { success: true, presets: [] };
			case 'geoipstatus': return { success: true, ready: true, version: 'demo' };
			case 'storagestatus': return { success: true, running: true, items: [] };
			case 'evloglist': return { success: true, running: true, events: [{ ts: NOW() - 60, level: 'info', source: 'demo', msg: 'Interactive static demo running in browser memory.' }] };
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
