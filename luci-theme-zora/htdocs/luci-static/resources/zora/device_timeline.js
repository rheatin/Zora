'use strict';
'require baseclass';
'require zora.dom as dom';
'require zora.rpc as zrpc';
'require zora.i18n as zi18n';
'require zora.icons as zicons';

var esc = dom.esc, byId = dom.byId, asArr = dom.asArr, pad2 = dom.pad2;
var fmtClockHM = dom.fmtClockHM, fmtClockHMS = dom.fmtClockHMS;
var fmtTime = zrpc.fmtTime, stripEmoji = zrpc.stripEmoji;

var BUCKET_SECS = { '5m': 300, '1h': 3600 };
var MONTH_SHORT = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
var KIND_CYCLE = ['all', 'online', 'offline'];
var MODE_LABELS = { exact: ['逐秒', 'Exact'], '5m': ['5分', '5m'], '1h': ['1时', '1h'] };
var CHEV_SVG = '<svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>';

function startOfDayTs(ts) {
	var d = new Date((Number(ts) || 0) * 1000);
	d.setHours(0, 0, 0, 0);
	return Math.floor(d.getTime() / 1000);
}

function fmtShortMD(dk, en) {
	var m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(dk || ''));
	if (!m) return dk;
	var mo = Number(m[2]), dy = Number(m[3]);
	return en ? (MONTH_SHORT[mo - 1] + ' ' + dy) : (mo + '月' + dy + '日');
}

function timeFilterLabel(tf, en) {
	if (!tf || tf === 'all') return en ? 'All Time' : '全部时间';
	if (tf === 'today') return en ? 'Today' : '今天';
	if (tf === 'yesterday') return en ? 'Yesterday' : '昨天';
	if (tf === '24h') return en ? 'Last 24h' : '近 24 小时';
	if (tf === '3d') return en ? 'Last 3d' : '近 3 天';
	if (tf.indexOf('day:') === 0) return fmtShortMD(tf.slice(4), en);
	return en ? 'All Time' : '全部时间';
}

function matchTimeFilter(evTs, tf, nowTs) {
	if (!tf || tf === 'all') return true;
	var ts = Number(evTs) || 0;
	if (!ts) return false;
	if (tf === '24h') return ts >= nowTs - 86400;
	if (tf === '3d') return ts >= nowTs - 3 * 86400;
	if (tf === 'today') return dateKey(ts) === dateKey(nowTs);
	if (tf === 'yesterday') return dateKey(ts) === dateKey(startOfDayTs(nowTs) - 1);
	if (tf.indexOf('day:') === 0) return dateKey(ts) === tf.slice(4);
	return true;
}

function kindLabel(k, en) { return k === 'online' ? (en ? 'Joined' : '上线') : (k === 'offline' ? (en ? 'Left' : '离线') : (en ? 'All' : '全部')); }
function modeLabel(m, en) { return MODE_LABELS[m] ? MODE_LABELS[m][en ? 1 : 0] : m; }

function dateKey(ts) {
	var n = Number(ts) || 0;
	if (!n) return '';
	var d = new Date(n * 1000);
	return d.getFullYear() + '-' + pad2(d.getMonth() + 1) + '-' + pad2(d.getDate());
}

function fmtDayDivider(ts, todayKey, yestKey, en) {
	var n = Number(ts) || 0;
	if (!n) return '';
	var d = new Date(n * 1000), dk = dateKey(n);
	var md = en ? (MONTH_SHORT[d.getMonth()] + ' ' + d.getDate()) : ((d.getMonth() + 1) + '月' + d.getDate() + '日');
	return (dk === todayKey ? (en ? 'Today · ' : '今天 · ') : (dk === yestKey ? (en ? 'Yesterday · ' : '昨天 · ') : '')) + md;
}

function fmtRelAge(ts, nowTs, en) {
	var n = Number(ts) || 0;
	if (!n) return '';
	var diff = Math.max(0, (Number(nowTs) || Math.floor(Date.now() / 1000)) - n);
	if (diff < 45) return en ? 'Just now' : '刚刚';
	if (diff < 3600) return Math.floor(diff / 60) + (en ? 'm ago' : 'm前');
	if (diff < 86400) return Math.floor(diff / 3600) + (en ? 'h ago' : 'h前');
	return Math.floor(diff / 86400) + (en ? 'd ago' : 'd前');
}

function fmtDurCN(sec) {
	var s = Math.max(0, Math.floor(Number(sec) || 0));
	if (s < 60) return s + 's';
	var d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60);
	return d > 0 ? (h > 0 ? d + 'd ' + h + 'h' : d + 'd') : (h > 0 ? (m > 0 ? h + 'h ' + m + 'm' : h + 'h') : m + 'm');
}

function devDisplayName(item) {
	var fb = zi18n.isEn() ? 'Unknown Client' : '未知设备';
	return item ? (stripEmoji(item.name || item.host || '') || item.ip || item.mac || fb) : fb;
}

function formatEventTitle(ev) {
	var en = zi18n.isEn(), parts = [devDisplayName(ev)];
	if (ev.ip) parts.push(ev.ip);
	if (ev.vendor) parts.push(stripEmoji(ev.vendor));
	parts.push(ev.kind === 'offline' ? (en ? 'Disconnected' : '已离线') : (en ? 'Connected' : '已上线'), fmtTime(ev.ts));
	if (ev.inferred) parts.push(en ? 'Hourly est.' : '历史小时推算');
	return parts.join(' · ');
}

function fmtEvDur(ev, en) {
	if (ev.kind === 'offline')
		return ev.duration_s >= 60 ? ((en ? 'Online ' : '在线 ') + fmtDurCN(ev.duration_s)) : (en ? 'Brief session' : '短暂连接');
	return ev.duration_s >= 60
		? (en ? ('Reconnected after ' + fmtDurCN(ev.duration_s)) : ('离线 ' + fmtDurCN(ev.duration_s) + ' 后重连'))
		: (en ? 'New session' : '刚刚接入');
}

function groupByDay(list, getTs, getCount, snapTs, en) {
	var todayKey = dateKey(snapTs), yestKey = dateKey(snapTs - 86400), secs = [], cur = null;
	for (var i = 0; i < list.length; i++) {
		var ts = getTs(list[i]), dk = dateKey(ts);
		if (!cur || cur.dk !== dk) { cur = { dk: dk, label: fmtDayDivider(ts, todayKey, yestKey, en), items: [], count: 0 }; secs.push(cur); }
		cur.items.push(list[i]);
		cur.count += getCount(list[i]);
	}
	return secs;
}

function dayHeaderHtml(label, count) {
	return '<div class="zora-ut-day"><span class="zora-ut-day-lbl">' + esc(label) + '</span><span class="zora-ut-day-rule" aria-hidden="true"></span>' +
		'<span class="tabular" style="font-size:11px;font-weight:500;color:var(--ink-muted);padding:0 2px;">' + count + '</span></div>';
}
function statusPillHtml(isOff, en) {
	return '<span class="zora-card-status" style="gap:4px;font-weight:500;color:' + (isOff ? 'var(--ink-muted)' : 'var(--ok)') +
		';"><span class="zora-status-dot"></span>' + esc(isOff ? (en ? 'Left' : '已离线') : (en ? 'Joined' : '已上线')) + '</span>';
}
function spineHtml(dotCls) {
	return '<div class="zora-ut-spine" aria-hidden="true"><span class="zora-ut-line"></span><span class="zora-ut-dot ' + dotCls + '"></span></div>';
}

return baseclass.extend({
	create: function(ov) {
		var inst = Object.create(this);
		inst.ov = ov || null; inst.data = null; inst.mode = 'exact'; inst.kindFilter = 'all'; inst.timeFilter = 'all'; inst.searchQuery = '';
		inst._cfg = { w: 6, h: 2 }; inst._renderedKey = ''; inst._renderedLang = null;
		inst._lastRenderSig = ''; inst._lastBadgeSig = ''; inst._eventRefs = []; inst._shellMounted = false;
		inst._rangePopEl = null; inst._rangePopOpen = false;
		return inst;
	},

	buildShell: function(cfg, meta) {
		var self = this, en = zi18n.isEn();
		if (cfg) this._cfg = cfg;
		meta = meta || {};
		var kindBtn = E('button', {
			'type': 'button', 'id': 'zora-dt-kind-btn', 'class': 'micro-pill',
			'title': en ? 'Filter events: All / Joined / Left' : '筛选事件类型：全部 / 上线 / 离线',
			'click': function() { self.kindFilter = KIND_CYCLE[(KIND_CYCLE.indexOf(self.kindFilter) + 1) % KIND_CYCLE.length]; self._syncHeader(); self.render(); }
		}, [E('span', { 'class': 'pill-mini-dot', 'aria-hidden': 'true' }), E('span', { 'id': 'zora-dt-kind-lbl' }, kindLabel(this.kindFilter, en))]);

		var modeSeg = E('div', { 'class': 'seg-control zora-mini-seg', 'id': 'zora-dt-modes' },
			['exact', '5m', '1h'].map(function(k) {
				return E('button', {
					'type': 'button', 'class': 'seg-btn' + (self.mode === k ? ' is-active' : ''), 'data-dt-mode': k,
					'click': function() { if (self.mode !== k) { self.mode = k; self._syncHeader(); self.render(); } }
				}, modeLabel(k, en));
			}));

		return E('div', { 'class': 'bento-inner' }, [
			E('div', { 'class': 'card-head' }, [
				E('div', { 'class': 'card-head-left' }, [
					E('h2', { 'class': 'card-title' }, meta.title || zi18n.t('card.device_timeline.title')),
					E('span', { 'class': 'zora-card-status tabular', 'id': 'zora-dt-online-badge', 'style': 'color:var(--ok);' }, en ? '0 Online' : '0 在线')
				]),
				E('div', { 'class': 'card-head-right' }, [kindBtn, modeSeg])
			]),
			E('div', { 'class': 'bento-body', 'id': 'zora-device-timeline-body' })
		]);
	},

	ingest: function(data) {
		if (!data || typeof data !== 'object') return;
		var p = data;
		if (p.modules && typeof p.modules === 'object' && p.modules.device_timeline) p = p.modules.device_timeline;
		else if (p.device_timeline && typeof p.device_timeline === 'object' && !Array.isArray(p.devices)) p = p.device_timeline;
		this.data = p;
	},

	_getCfg: function() {
		var ov = this.ov;
		this._cfg = (ov && typeof ov.getWidgetCfg === 'function' && ov.getWidgetCfg('device_timeline')) || this._cfg || { w: 6, h: 2 };
		return this._cfg;
	},

	_computeSnapshot: function() {
		var d = this.data || {}, rawDevices = asArr(d.devices), rawEvents = asArr(d.events);
		var nowTs = Number(d.ts) || Math.floor(Date.now() / 1000);
		var devByMac = {}, onlineCount = 0, steadyCount = 0, invByMac = {}, invByIp = {};
		for (var i = 0; i < rawDevices.length; i++) {
			var dev = rawDevices[i];
			if (!dev) continue;
			var mac = String(dev.mac || '').toLowerCase();
			if (mac) devByMac[mac] = dev;
			if (dev.online) onlineCount++;
			if (dev.always_online) steadyCount++;
		}
		var invList = (this.ov && Array.isArray(this.ov.devInv)) ? this.ov.devInv : [];
		for (var ii = 0; ii < invList.length; ii++) {
			var iv = invList[ii];
			if (!iv) continue;
			if (iv.mac) invByMac[String(iv.mac).toLowerCase()] = iv;
			if (iv.ip) invByIp[iv.ip] = iv;
		}
		var events = [], joins24 = 0, leaves24 = 0, cutoff24 = nowTs - 86400;
		for (var j = 0; j < rawEvents.length; j++) {
			var ev = rawEvents[j];
			if (!ev || typeof ev !== 'object') continue;
			var evTs = Number(ev.ts) || 0;
			var emac = String(ev.mac || '').toLowerCase(), refDev = emac ? devByMac[emac] : null;
			var eip = ev.ip || (refDev && refDev.ip) || '', inv = (emac && invByMac[emac]) || (eip && invByIp[eip]) || null;
			var kind = (ev.kind === 'offline') ? 'offline' : 'online';
			if (evTs >= cutoff24) {
				if (kind === 'online') joins24++; else leaves24++;
			}
			events.push({
				ts: evTs, kind: kind, mac: emac, ip: eip || (inv && inv.ip) || '',
				name: ev.name || (refDev && refDev.name) || (inv && inv.host) || '',
				host: ev.host || (refDev && refDev.host) || (inv && inv.host) || '',
				vendor: ev.vendor || (refDev && refDev.vendor) || (inv && inv.vendor) || '',
				device_type: (inv && inv.device_type) || ev.device_type || (refDev && refDev.device_type) || '',
				icon: (inv && inv.icon != null) ? inv.icon : (ev.icon || (refDev && refDev.icon) || ''),
				duration_s: Number(ev.duration_s) || 0, inferred: !!ev.inferred, _dev: refDev || null
			});
		}
		events.sort(function(a, b) {
			if (a.ts !== b.ts) return b.ts - a.ts;
			if (a.kind !== b.kind) return a.kind < b.kind ? -1 : 1;
			return a.mac < b.mac ? -1 : (a.mac > b.mac ? 1 : 0);
		});
		var sum = (d.summary && typeof d.summary === 'object') ? d.summary : {};
		var events24 = joins24 + leaves24;
		return {
			ts: nowTs, devByMac: devByMac, events: events, events24: events24, joins24: joins24, leaves24: leaves24,
			summary: {
				total: sum.total_devices != null ? Number(sum.total_devices) : rawDevices.length,
				online: sum.online_now != null ? Number(sum.online_now) : onlineCount,
				steady: sum.steady_online != null ? Number(sum.steady_online) : steadyCount
			}
		};
	},

	_syncHeader: function(snap) {
		var ov = this.ov, lang = zi18n.getLang(), en = (lang === 'en'), self = this;
		var badge = byId(ov, 'zora-dt-online-badge');
		if (badge && snap) {
			var badgeSig = snap.summary.online + '|' + snap.summary.steady + '|' + lang;
			if (this._lastBadgeSig !== badgeSig || !badge.childNodes.length) {
				var txt = snap.summary.online + (en ? ' Online' : ' 在线') + (snap.summary.steady > 0 ? (' · ' + snap.summary.steady + (en ? ' Steady' : ' 常驻')) : '');
				badge.className = 'zora-card-status tabular';
				badge.style.color = snap.summary.online > 0 ? 'var(--ok)' : 'var(--ink-muted)';
				badge.innerHTML = '<span class="zora-status-dot"></span><span>' + esc(txt) + '</span>';
				this._lastBadgeSig = badgeSig;
			}
		}
		var kindBtn = byId(ov, 'zora-dt-kind-btn');
		if (kindBtn) {
			kindBtn.title = en ? 'Filter events: All / Joined / Left' : '筛选事件类型：全部 / 上线 / 离线';
			kindBtn.classList.toggle('is-active', this.kindFilter !== 'all');
			kindBtn.classList.toggle('is-online', this.kindFilter === 'online');
			kindBtn.classList.toggle('is-offline', this.kindFilter === 'offline');
			var lbl = byId(ov, 'zora-dt-kind-lbl');
			if (lbl) lbl.textContent = kindLabel(this.kindFilter, en);
		}
		var modeEl = byId(ov, 'zora-dt-modes');
		if (modeEl) modeEl.querySelectorAll('[data-dt-mode]').forEach(function(btn) {
			var k = btn.getAttribute('data-dt-mode');
			btn.textContent = modeLabel(k, en);
			btn.classList.toggle('is-active', k === self.mode);
		});
	},

	_openEventInspector: function(ev) {
		var ov = this.ov;
		if (!ov || typeof ov.openInspector !== 'function' || !ev) return;
		var d = ev._dev || {};
		ov.openInspector(ev.ip || d.ip || '', ev.mac || d.mac || '', false, {
			ip: ev.ip || d.ip || '', mac: ev.mac || d.mac || '', host: ev.host || ev.name || d.name || '',
			name: devDisplayName(ev), vendor: ev.vendor || d.vendor || '', device_type: ev.device_type || d.device_type || '',
			icon: ev.icon || d.icon || '', blocked: !!d.blocked, dn_bps: Number(d.dn_bps) || 0, up_bps: Number(d.up_bps) || 0,
			dn: Number(d.bytes_24h) || 0, up: 0, conns: Number(d.conns) || 0
		});
	},

	_closeRangePop: function() {
		this._rangePopOpen = false;
		if (this._rangePopEl) this._rangePopEl.classList.remove('is-open');
	},

	_toggleRangePop: function(btn) {
		if (!btn) return;
		if (this._rangePopOpen) { this._closeRangePop(); return; }
		var self = this, en = zi18n.isEn();
		var snap = this._lastSnap || this._computeSnapshot();
		var nowTs = snap.ts, events = snap.events || [];
		var todayKey = dateKey(nowTs), yestKey = dateKey(startOfDayTs(nowTs) - 1);
		var counts = { all: events.length, today: 0, yesterday: 0, '24h': 0, '3d': 0 };
		var dayCounts = {};
		for (var i = 0; i < events.length; i++) {
			var ts = Number(events[i].ts) || 0, dk = dateKey(ts);
			if (dk === todayKey) counts.today++;
			else if (dk === yestKey) counts.yesterday++;
			else if (dk) dayCounts[dk] = (dayCounts[dk] || 0) + 1;
			if (ts >= nowTs - 86400) counts['24h']++;
			if (ts >= nowTs - 3 * 86400) counts['3d']++;
		}
		var olderDays = Object.keys(dayCounts).sort().reverse();
		if (!this._rangePopEl) {
			var pop = document.createElement('div');
			pop.id = 'zora-dt-range-pop';
			pop.className = 'zora-ut-range-pop glass-overlay-panel';
			pop.setAttribute('role', 'menu');
			document.body.appendChild(pop);
			pop.addEventListener('click', function(e) {
				var it = e.target && e.target.closest && e.target.closest('[data-dt-range]');
				if (!it) return;
				var val = it.getAttribute('data-dt-range') || 'all';
				self._closeRangePop();
				if (self.timeFilter !== val) { self.timeFilter = val; self.render(); }
			});
			this._rangePopEl = pop;
			if (!this._rangeDocBound) {
				this._rangeDocBound = true;
				document.addEventListener('click', function(e) {
					if (!self._rangePopOpen) return;
					var t = e.target;
					if (t && t.closest && (t.closest('#zora-dt-range-pop') || t.closest('#zora-dt-range-btn'))) return;
					self._closeRangePop();
				});
				document.addEventListener('keydown', function(e) {
					if (e.key === 'Escape' && self._rangePopOpen) self._closeRangePop();
				});
			}
		}
		var itemHtml = function(val, lbl, cnt) {
			var active = (self.timeFilter === val);
			return '<button type="button" role="menuitemradio" aria-checked="' + (active ? 'true' : 'false') +
				'" class="zora-ut-range-item' + (active ? ' is-active' : '') + (cnt === 0 && val !== 'all' ? ' is-empty' : '') +
				'" data-dt-range="' + esc(val) + '"><span>' + esc(lbl) + '</span><span class="zora-ut-range-cnt tabular">' + cnt + '</span></button>';
		};
		var html = [
			itemHtml('all', en ? 'All Time' : '全部时间', counts.all),
			itemHtml('today', en ? 'Today' : '今天', counts.today),
			itemHtml('yesterday', en ? 'Yesterday' : '昨天', counts.yesterday),
			itemHtml('24h', en ? 'Last 24h' : '近 24 小时', counts['24h']),
			itemHtml('3d', en ? 'Last 3d' : '近 3 天', counts['3d'])
		];
		if (olderDays.length > 0) {
			html.push('<div class="zora-ut-range-sep" role="separator"></div>');
			for (var d = 0; d < olderDays.length; d++) {
				var dk2 = olderDays[d];
				html.push(itemHtml('day:' + dk2, fmtShortMD(dk2, en), dayCounts[dk2]));
			}
		}
		this._rangePopEl.innerHTML = html.join('');
		var r = btn.getBoundingClientRect(), pw = 176, margin = 8;
		var left = Math.min(Math.max(margin, r.right - pw), Math.max(margin, window.innerWidth - pw - margin));
		this._rangePopEl.style.left = Math.round(left) + 'px';
		this._rangePopEl.style.top = '0px';
		var ph = Math.min(this._rangePopEl.scrollHeight || 220, 320, Math.floor(window.innerHeight * 0.6));
		var below = window.innerHeight - r.bottom - margin;
		var top = (below >= ph + 6 || r.top < ph + margin) ? Math.min(r.bottom + 6, Math.max(margin, window.innerHeight - ph - margin)) : Math.max(margin, r.top - ph - 6);
		this._rangePopEl.style.top = Math.round(top) + 'px';
		this._rangePopEl.classList.add('is-open');
		this._rangePopOpen = true;
	},

	_ensureScaffold: function(box) {
		var lang = zi18n.getLang(), en = (lang === 'en'), self = this;
		if (this._shellMounted && this._renderedLang === lang && box.querySelector('#zora-dt-scroll')) return;
		this._renderedLang = lang;
		var ph = en ? 'Filter client...' : '筛选终端...';
		var rangeTip = en ? 'Filter by time range' : '按时间范围筛选';
		box.innerHTML =
			'<div class="zora-ut-wrap" id="zora-dt-wrap"><div class="zora-ut-bar"><div class="zora-ut-stats tabular" id="zora-dt-stats"></div>' +
			'<div class="zora-ut-controls">' +
			'<button type="button" id="zora-dt-range-btn" class="micro-pill zora-range-trigger" title="' + esc(rangeTip) + '" aria-haspopup="menu">' +
			'<span class="zora-range-trigger-lbl" id="zora-dt-range-lbl">' + esc(timeFilterLabel(this.timeFilter, en)) + '</span>' +
			'<span class="zora-range-trigger-chev" aria-hidden="true">' + CHEV_SVG + '</span></button>' +
			'<div class="zora-ut-search-wrap"><svg class="zora-ut-search-ico" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>' +
			'<input type="search" id="zora-dt-search" class="zora-ut-search" placeholder="' + esc(ph) + '" autocomplete="off" spellcheck="false" aria-label="' + esc(ph) + '">' +
			'</div></div></div><div class="zora-ut-scroll" id="zora-dt-scroll"></div></div>';
		var searchEl = box.querySelector('#zora-dt-search');
		if (searchEl) {
			searchEl.value = this.searchQuery || '';
			searchEl.addEventListener('input', function() { self.searchQuery = String(searchEl.value || '').trim(); self.render(); });
		}
		if (!box._utBound) {
			box._utBound = true;
			var openRow = function(row) {
				var idx = Number(row.getAttribute('data-ut-ev-idx'));
				if (!isNaN(idx) && self._eventRefs[idx]) self._openEventInspector(self._eventRefs[idx]);
			};
			box.addEventListener('click', function(e) {
				var t = e.target;
				if (!t || !t.closest) return;
				var rbtn = t.closest('#zora-dt-range-btn');
				if (rbtn) { self._toggleRangePop(rbtn); return; }
				if (t.closest('[data-ut-reset]')) {
					self.kindFilter = 'all'; self.timeFilter = 'all'; self.searchQuery = '';
					var inp = box.querySelector('#zora-dt-search'); if (inp) inp.value = '';
					self._closeRangePop(); self._syncHeader(); self.render(); return;
				}
				var row = t.closest('[data-ut-ev-idx]'); if (row) openRow(row);
			});
			box.addEventListener('keydown', function(e) {
				if (e.key !== 'Enter' && e.key !== ' ') return;
				var row = e.target && e.target.closest && e.target.closest('[data-ut-ev-idx]');
				if (row) { e.preventDefault(); openRow(row); }
			});
		}
		this._shellMounted = true;
	},

	_filterEvents: function(events, nowTs) {
		var kind = this.kindFilter, tf = this.timeFilter, q = (this.searchQuery || '').toLowerCase();
		if (kind === 'all' && (!tf || tf === 'all') && !q) return events;
		return events.filter(function(ev) {
			if (!matchTimeFilter(ev.ts, tf, nowTs)) return false;
			if (kind !== 'all' && ev.kind !== kind) return false;
			if (!q) return true;
			return (devDisplayName(ev) + ' ' + (ev.name || '') + ' ' + (ev.ip || '') + ' ' + (ev.mac || '') + ' ' + (ev.vendor || '')).toLowerCase().indexOf(q) !== -1;
		});
	},

	_renderExactSections: function(events, snap) {
		var en = zi18n.isEn(), html = [];
		var secs = groupByDay(events, function(e) { return e.ts; }, function() { return 1; }, snap.ts, en);
		for (var s = 0; s < secs.length; s++) {
			html.push(dayHeaderHtml(secs[s].label, secs[s].count), '<div class="zora-ut-group">');
			for (var r = 0; r < secs[s].items.length; r++) {
				var item = secs[s].items[r], evIdx = this._eventRefs.length;
				this._eventRefs.push(item);
				var isOff = item.kind === 'offline', stCls = isOff ? 'is-offline' : 'is-online';
				var relTxt = item.inferred ? (en ? '~Hourly' : '约整点') : fmtRelAge(item.ts, snap.ts, en);
				html.push(
					'<div class="zora-ut-row ' + stCls + (item.inferred ? ' is-inferred' : '') + '" role="button" tabindex="0" data-ut-ev-idx="' + evIdx + '" title="' + esc(formatEventTitle(item)) + '">' +
					'<div class="zora-ut-time"><span class="zora-ut-clock mono tabular">' + esc(fmtClockHMS(item.ts)) + '</span><span class="zora-ut-rel">' + esc(relTxt) + '</span></div>' +
					spineHtml(stCls) + '<div class="zora-ut-main">' + zicons.deviceBadgeHTML(item, 18, 'is-micro') +
					'<div class="zora-ut-ident"><span class="zora-ut-name">' + esc(devDisplayName(item)) + '</span>' +
					(item.ip ? ('<span class="zora-ut-ip mono tabular">' + esc(item.ip) + '</span>') : '') + '</div>' +
					'<div class="zora-ut-meta">' + statusPillHtml(isOff, en) + '<span class="zora-ut-dur tabular">' + esc(fmtEvDur(item, en)) + '</span></div></div></div>'
				);
			}
			html.push('</div>');
		}
		return html.join('');
	},

	_renderBucketSections: function(events, snap, bucketSec) {
		var en = zi18n.isEn(), buckets = [], bMap = {}, html = [];
		for (var i = 0; i < events.length; i++) {
			var ev = events[i], bTs = Math.floor(ev.ts / bucketSec) * bucketSec, b = bMap[bTs];
			if (!b) { b = { ts: bTs, joins: 0, leaves: 0, events: [] }; bMap[bTs] = b; buckets.push(b); }
			b.events.push(ev);
			if (ev.kind === 'offline') b.leaves++; else b.joins++;
		}
		buckets.sort(function(a, b) { return b.ts - a.ts; });
		var secs = groupByDay(buckets, function(b) { return b.ts; }, function(b) { return b.events.length; }, snap.ts, en);
		for (var s = 0; s < secs.length; s++) {
			html.push(dayHeaderHtml(secs[s].label, secs[s].count), '<div class="zora-ut-group">');
			for (var k = 0; k < secs[s].items.length; k++) {
				var bkt = secs[s].items[k], dotCls = (bkt.joins && bkt.leaves) ? 'is-mixed' : (bkt.joins ? 'is-online' : 'is-offline'), deltas = [];
				if (bkt.joins) deltas.push('<span class="zora-ut-bdelta is-online tabular">+' + bkt.joins + (en ? ' Joined' : ' 上线') + '</span>');
				if (bkt.leaves) deltas.push('<span class="zora-ut-bdelta is-offline tabular">-' + bkt.leaves + (en ? ' Left' : ' 离线') + '</span>');
				var mini = [];
				for (var m = 0; m < bkt.events.length; m++) {
					var evItem = bkt.events[m], evIdx = this._eventRefs.length, isOff = evItem.kind === 'offline', stCls = isOff ? 'is-offline' : 'is-online';
					this._eventRefs.push(evItem);
					mini.push(
						'<div class="zora-ut-mini-row ' + stCls + '" role="button" tabindex="0" data-ut-ev-idx="' + evIdx + '" title="' + esc(formatEventTitle(evItem)) + '">' +
						'<span class="zora-ut-mini-dot ' + stCls + '" aria-hidden="true"></span>' + zicons.deviceBadgeHTML(evItem, 16, 'is-micro') +
						'<span class="zora-ut-name">' + esc(devDisplayName(evItem)) + '</span>' +
						(evItem.ip ? ('<span class="zora-ut-ip mono tabular">' + esc(evItem.ip) + '</span>') : '') +
						'<span class="zora-ut-mini-right"><span class="zora-ut-mini-ts mono tabular">' + esc(fmtClockHMS(evItem.ts)) + '</span>' +
						statusPillHtml(isOff, en) + '<span class="zora-ut-dur tabular">' + esc(fmtEvDur(evItem, en)) + '</span></span></div>'
					);
				}
				html.push(
					'<div class="zora-ut-bucket"><div class="zora-ut-time"><span class="zora-ut-clock mono tabular">' + esc(fmtClockHM(bkt.ts)) +
					'</span><span class="zora-ut-rel">' + esc(fmtRelAge(bkt.ts, snap.ts, en)) + '</span></div>' + spineHtml(dotCls) +
					'<div class="zora-ut-bucket-body"><div class="zora-ut-bucket-head">' + deltas.join('<span class="zora-ut-stat-sep">·</span>') +
					'</div><div class="zora-ut-mini-list">' + mini.join('') + '</div></div></div>'
				);
			}
			html.push('</div>');
		}
		return html.join('');
	},

	render: function() {
		var box = byId(this.ov, 'zora-device-timeline-body');
		if (!box) return;
		var lang = zi18n.getLang(), en = (lang === 'en');
		if (!this.data) {
			this._shellMounted = false; this._renderedLang = null; this._lastRenderSig = '';
			if (box._dtLoadingLang === lang && box.childNodes.length > 0) return;
			this._syncHeader(null);
			box.innerHTML = '<div class="clients-empty">' + esc(zi18n.t('common.loading')) + '</div>';
			box._dtLoadingLang = lang;
			return;
		}
		box._dtLoadingLang = '';
		this._ensureScaffold(box);
		var wrapEl = box.querySelector('#zora-dt-wrap'), statsEl = box.querySelector('#zora-dt-stats'), scrollEl = box.querySelector('#zora-dt-scroll');
		if (!wrapEl || !statsEl || !scrollEl) return;

		var snap = this._computeSnapshot(), cfg = this._getCfg(), w = Number(cfg && cfg.w) || 6, h = Number(cfg && cfg.h) || 2;
		this._lastSnap = snap;
		var ev0 = snap.events[0] || null, iconParts = [];
		for (var ii = 0, lim = Math.min(snap.events.length, 80); ii < lim; ii++) {
			var ie = snap.events[ii];
			iconParts.push(ie.mac + ':' + (ie.name || '') + ':' + (ie.ip || '') + ':' + (ie.icon || '') + ':' + (ie.device_type || ''));
		}
		var sig = [this.mode, this.kindFilter, this.timeFilter, this.searchQuery, lang, w, h, snap.summary.online, snap.summary.steady, snap.events24, snap.joins24, snap.leaves24,
			snap.events.length, ev0 ? ev0.ts : 0, ev0 ? ev0.kind : '', Math.floor((snap.ts || 0) / 60), iconParts.join(',')].join('|');
		if (sig === this._lastRenderSig && scrollEl.childNodes.length > 0) return;

		var renderKey = this.mode + '|' + this.kindFilter + '|' + this.timeFilter + '|' + this.searchQuery;
		var prevScrollTop = (this._renderedKey === renderKey) ? scrollEl.scrollTop : 0;
		this._syncHeader(snap);
		var rangeLbl = box.querySelector('#zora-dt-range-lbl'), rangeBtn = box.querySelector('#zora-dt-range-btn');
		if (rangeLbl) rangeLbl.textContent = timeFilterLabel(this.timeFilter, en);
		if (rangeBtn) rangeBtn.classList.toggle('is-active', this.timeFilter !== 'all');

		wrapEl.className = 'zora-ut-wrap is-h' + h + (w <= 4 ? ' is-w4' : (w >= 12 ? ' is-w12' : ''));
		wrapEl.setAttribute('data-h', String(h)); wrapEl.setAttribute('data-w', String(w));

		var tfActive = (this.timeFilter && this.timeFilter !== 'all');
		var timeEvents = tfActive ? snap.events.filter(function(ev) { return matchTimeFilter(ev.ts, this.timeFilter, snap.ts); }, this) : snap.events;
		var filtered = this._filterEvents(snap.events, snap.ts), isFiltered = (this.kindFilter !== 'all' || tfActive || !!this.searchQuery);
		var statTotal = tfActive ? timeEvents.length : snap.events24;
		var statJoins = snap.joins24, statLeaves = snap.leaves24;
		if (tfActive) {
			statJoins = 0; statLeaves = 0;
			for (var ti = 0; ti < timeEvents.length; ti++) { if (timeEvents[ti].kind === 'offline') statLeaves++; else statJoins++; }
		}
		var statPrefix = tfActive ? timeFilterLabel(this.timeFilter, en) : '24h';
		statsEl.innerHTML =
			'<span>' + (en ? (esc(statPrefix) + ' <strong>' + statTotal + '</strong> events') : (esc(statPrefix) + ' 变更 <strong>' + statTotal + '</strong> 次')) + '</span>' +
			(!tfActive && snap.events.length > snap.events24 ? ('<span class="zora-ut-stat-sep">·</span><span>' + (en ? (snap.events.length + ' retained') : ('留存 ' + snap.events.length + ' 条')) + '</span>') : '') +
			'<span class="zora-ut-stat-sep">·</span><span class="zora-ut-stat-up">↑ ' + statJoins + (en ? ' Joined' : ' 上线') + '</span>' +
			'<span class="zora-ut-stat-dn">↓ ' + statLeaves + (en ? ' Left' : ' 离线') + '</span>' +
			(snap.summary.steady > 0 ? ('<span class="zora-ut-stat-sep zora-ut-steady-sep">·</span><span class="zora-ut-steady">' +
				(en ? ('<strong>' + snap.summary.steady + '</strong> Steady (quiet)') : ('常驻 <strong>' + snap.summary.steady + '</strong> 台（已静默）')) + '</span>') : '') +
			(isFiltered && (this.kindFilter !== 'all' || !!this.searchQuery) ? ('<span class="zora-ut-stat-sep">·</span><span class="zora-ut-match">' + (en ? (filtered.length + ' matched') : ('匹配 ' + filtered.length + ' 条')) + '</span>') : '');

		this._eventRefs = [];
		if (snap.events.length === 0) {
			scrollEl.innerHTML = '<div class="zora-ut-empty"><span class="zora-ut-empty-ico" aria-hidden="true">' +
				'<svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="m9 12 2 2 4-4"/></svg></span>' +
				'<div class="zora-ut-empty-title">' + (en ? 'No Transitions in Past 24h' : '过去 24 小时无上下线变更') + '</div>' +
				'<div class="zora-ut-empty-sub">' + (en ? (snap.summary.online + ' clients currently online with no state changes') : ('当前 ' + snap.summary.online + ' 台设备保持在线')) + '</div></div>';
		} else if (filtered.length === 0) {
			scrollEl.innerHTML = dom.emptyState(en ? 'No Matching Events' : '无匹配记录',
				en ? 'No client state changes match the active filter' : '当前筛选条件下未命中任何记录',
				'<button type="button" class="micro-pill" data-ut-reset="1">' + (en ? 'Reset Filter' : '重置筛选') + '</button>', 'zora-ut-empty is-filter');
		} else if (this.mode === 'exact') {
			scrollEl.innerHTML = this._renderExactSections(filtered, snap);
		} else {
			scrollEl.innerHTML = this._renderBucketSections(filtered, snap, BUCKET_SECS[this.mode] || 300);
		}
		this._lastRenderSig = sig; this._renderedKey = renderKey;
		if (prevScrollTop > 0) scrollEl.scrollTop = prevScrollTop;
	}
});
