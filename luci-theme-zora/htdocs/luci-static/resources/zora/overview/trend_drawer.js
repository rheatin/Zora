'use strict';
'require baseclass';
'require zora.dom as dom';
'require zora.i18n as zi18n';
'require zora.rpc as zrpc';
'require zora.icons as zicons';
'require zora.ui_controls as zui';
'require zora.overview.format as F';

var esc = dom.esc, asArr = dom.asArr, hRow = dom.row;
var safeCall = zrpc.safeCall, fmtBytes = zrpc.fmtBytes;
var T = F.T, Ltxt = F.Ltxt, hBtn = F.hBtn, bindActivate = F.bindActivate, syncSegSlidersSafe = F.syncSegSlidersSafe;
var fmtBytesCompact = F.fmtBytesCompact, ingressTagHtml = F.ingressTagHtml;

return baseclass.extend({
	mountTrendDrawer: function() {
		var old = dom.byId('zora-trend-drawer');
		if (old) old.remove();
		var self = this, host = dom.byId('zora-overlays-root') || document.body;
		var drawer = E('aside', { 'class': 'glass-drawer glass-overlay-panel zora-trend-drawer', 'id': 'zora-trend-drawer', 'aria-label': Ltxt('时段设备流量明细', 'Bucket Client Breakdown') }, [
			E('div', { 'class': 'sheet-grabber', 'aria-hidden': 'true' }),
			E('div', { 'id': 'zora-td-content', 'class': 'zora-td-content' })
		]);
		host.appendChild(drawer);
		if (window.ZoraShell && window.ZoraShell.bindSheetSwipe) window.ZoraShell.bindSheetSwipe(drawer, function() { self.closeTrendDrawer(true); });
		this.trendDrawerEl = drawer;
	},

	openTrendDrawer: function(idx) {
		var st = this._trendState, self = this;
		if (!st || !st.pts || !st.pts.length || !this.trendDrawerEl) return;
		if (window.ZoraShell && window.ZoraShell.bindSheetSwipe) window.ZoraShell.bindSheetSwipe(this.trendDrawerEl, function() { self.closeTrendDrawer(true); });
		var clampedIdx = Math.max(0, Math.min(st.pts.length - 1, Number(idx) || 0)), item = st.pts[clampedIdx];
		if (!item) return;
		var alreadyOpen = !!(this.trendDrawerEl && this.trendDrawerEl.classList.contains('is-open'));
		if (!alreadyOpen) {
			if (window.ZoraShell) window.ZoraShell.closeOverlays();
			else {
				this.closeInspector(false); this.closeWidgetDrawer(false); this.closeTimeSliceDrawer(false); this.closeRangePopover(false);
				if (this.zwidgets) this.zwidgets.closeAllOverlays(false);
				if (this.zproxymap) this.zproxymap.closeOverlays(false);
			}
			var oldBox = dom.byId('zora-td-content');
			if (oldBox) oldBox.innerHTML = '';
			this._trendDrawerComputed = null;
		}
		this.trendDrawerIdx = clampedIdx; this.trendDrawerSort = this.trendDrawerSort || 'total';
		var reqSeq = ++this._trendDrawerSeq, scrim = dom.byId('zora-scrim');
		if (scrim) scrim.classList.add('is-open');
		document.body.classList.add('zora-overlay-lock');
		this.trendDrawerEl.classList.add('is-open');
		this._trendDrawerData = { idx: clampedIdx, item: item, res: null, loading: true };
		this.renderTrendDrawerBody();

		var keyStr = String((item.pt && item.pt.key) || '').trim();
		var wantOpts = { want_1s: this.wants1sSampling() };
		var rpcCall = /^\d{4}-\d{2}-\d{2}\s+\d{2}$/.test(keyStr) ? zrpc.callTrafficLive('custom', '', keyStr, keyStr, undefined, undefined, wantOpts)
			: (/^\d{4}-\d{2}-\d{2}$/.test(keyStr) ? zrpc.callTrafficLive('day', keyStr, '', '', undefined, undefined, wantOpts)
			: zrpc.callTrafficLive(this.trafficRange || 'today', '', this.trafficRange === 'custom' ? (this.customStart || '') : '', this.trafficRange === 'custom' ? (this.customEnd || '') : '', undefined, undefined, wantOpts));
		safeCall(rpcCall).then(function(res) {
			if (reqSeq !== self._trendDrawerSeq || !self.trendDrawerEl || !self.trendDrawerEl.classList.contains('is-open')) return;
			self._trendDrawerData = { idx: clampedIdx, item: item, res: res || {}, loading: false };
			self.renderTrendDrawerBody();
		});
	},

	renderTrendDrawerBody: function() {
		var box = dom.byId('zora-td-content'), data = this._trendDrawerData, st = this._trendState;
		if (!box || !data || !st || !st.pts || !st.pts.length) return;
		var self = this, idx = data.idx, item = data.item, totalPts = st.pts.length, honkOn = this.isHonkRunning();
		var titleText = this.formatTrendDetailTitle(item.pt.label) + ' · ' + Ltxt('设备流量明细', 'Client Breakdown');
		var prevSvg = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="15 18 9 12 15 6"/></svg>';
		var nextSvg = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="9 18 15 12 9 6"/></svg>';
		var headerHtml = function(subText) {
			return hRow('ztd-head', [
				'<div class="ztd-head-info"><div class="ztd-title">' + esc(titleText) + '</div><div class="ztd-sub tabular">' + esc(subText) + '</div></div>',
				hRow('ztd-head-actions', [
					hBtn('micro-pill zora-icon-pill', prevSvg, { id: 'zora-td-prev', title: Ltxt('上一时段', 'Previous'), 'aria-label': Ltxt('上一时段', 'Previous'), disabled: idx <= 0 }),
					hBtn('micro-pill zora-icon-pill', nextSvg, { id: 'zora-td-next', title: Ltxt('下一时段', 'Next'), 'aria-label': Ltxt('下一时段', 'Next'), disabled: idx >= totalPts - 1 }),
					hBtn('btn-ghost is-sm', esc(T('common.close')), { id: 'zora-td-close' })
				])
			]);
		};
		var patchHeader = function(subText) {
			var tEl = box.querySelector('.ztd-title'), sEl = box.querySelector('.ztd-sub');
			var p = dom.byId('zora-td-prev'), n = dom.byId('zora-td-next');
			if (tEl) tEl.textContent = titleText;
			if (sEl) sEl.textContent = subText;
			if (p) p.disabled = idx <= 0;
			if (n) n.disabled = idx >= totalPts - 1;
		};
		var bindHeaderEvents = function() {
			var p = dom.byId('zora-td-prev'), n = dom.byId('zora-td-next'), c = dom.byId('zora-td-close');
			if (p) p.addEventListener('click', function() {
				var cur = self._trendDrawerData ? self._trendDrawerData.idx : self.trendDrawerIdx;
				if (cur > 0) self.openTrendDrawer(cur - 1);
			});
			if (n) n.addEventListener('click', function() {
				var cur = self._trendDrawerData ? self._trendDrawerData.idx : self.trendDrawerIdx;
				var pts = self._trendState && self._trendState.pts ? self._trendState.pts : null;
				if (pts && cur < pts.length - 1) self.openTrendDrawer(cur + 1);
			});
			if (c) c.addEventListener('click', function() { self.closeTrendDrawer(true); });
		};
		var bindSortEvents = function() {
			box.querySelectorAll('[data-td-sort]').forEach(function(btn) {
				btn.addEventListener('click', function() {
					var nextSort = btn.getAttribute('data-td-sort') || 'total';
					if (self.trendDrawerSort === nextSort) return;
					self.trendDrawerSort = nextSort;
					box.querySelectorAll('[data-td-sort]').forEach(function(b) {
						var on = (b.getAttribute('data-td-sort') || 'total') === nextSort;
						b.classList.toggle('is-active', on);
						b.setAttribute('aria-selected', String(on));
					});
					syncSegSlidersSafe(box);
					self._renderTrendDrawerList(false);
				});
			});
		};
		var langKey = zi18n.isEn() ? 'en' : 'zh';
		var sameLang = box.getAttribute('data-td-lang') === langKey;
		var headEl = sameLang ? box.querySelector('.ztd-head') : null;
		var kpiEl = sameLang ? dom.byId('zora-td-kpi') : null;
		var listEl = sameLang ? dom.byId('zora-td-list') : null;
		var hasDataShell = !!(headEl && kpiEl && listEl);

		if (data.loading || !data.res) {
			var loadSub = Ltxt('正在加载时段终端统计…', 'Loading bucket statistics…');
			if (hasDataShell) {
				patchHeader(loadSub);
				kpiEl.style.transition = 'opacity 140ms ease';
				kpiEl.style.opacity = '0.55';
				listEl.style.transition = 'opacity 140ms ease';
				listEl.style.opacity = '0.55';
				return;
			}
			if (headEl) { patchHeader(loadSub); return; }
			box.innerHTML = headerHtml(loadSub) + '<div class="ztd-skel-wrap">' + zui.skeletonRowsHtml(6) + '</div>';
			box.setAttribute('data-td-lang', langKey);
			bindHeaderEvents(); return;
		}

		var res = data.res || {}, invByIp = {}, invByMac = {}, devs = [];
		asArr(this.devInv).forEach(function(d) { if (d.ip) invByIp[d.ip] = d; if (d.mac) invByMac[String(d.mac).toLowerCase()] = d; });
		var devSumTotal = 0, devSumDD = 0, devSumDU = 0, devSumPD = 0, devSumPU = 0;
		asArr(res.devices).forEach(function(d) {
			var inv = (d.ip && invByIp[d.ip]) || (d.mac ? invByMac[String(d.mac).toLowerCase()] : null);
			var mac = d.mac || (inv && inv.mac) || '', ip = d.ip || (inv && inv.ip) || '', rawHost = (inv && inv.host) || '', vendor = (inv && inv.vendor) || '';
			var d_dn = Number(d.direct_dn != null ? d.direct_dn : (d.direct || 0)), d_up = Number(d.direct_up || 0);
			var p_dn = honkOn ? Number(d.proxy_dn != null ? d.proxy_dn : (d.proxy || 0)) : 0, p_up = honkOn ? Number(d.proxy_up || 0) : 0;
			var directTot = Number(d.direct != null ? d.direct : (d_dn + d_up)), proxyTot = honkOn ? Number(d.proxy != null ? d.proxy : (p_dn + p_up)) : 0;
			var tot = honkOn ? Number(d.total != null ? d.total : (directTot + proxyTot)) : directTot;
			if (!(tot > 0)) return;
			devSumTotal += tot; devSumDD += d_dn; devSumDU += d_up; devSumPD += p_dn; devSumPU += p_up;
			devs.push({ ip: ip, mac: mac, host: rawHost, vendor: vendor, device_type: (inv && inv.device_type) || d.device_type || '', icon: (inv && inv.icon != null) ? inv.icon : (d.icon || ''), ingress: d.ingress || (inv && inv.ingress) || '', ingress_tag: d.ingress_tag || (inv && inv.ingress_tag) || '', name: zrpc.stripEmoji(rawHost || vendor || d.name || '') || ip || mac || '-', total: tot, direct: directTot, proxy: proxyTot, direct_dn: d_dn, direct_up: d_up, proxy_dn: p_dn, proxy_up: p_up });
		});

		var sumObj = res.summary || {}, bucketTotal = Number(sumObj.total_bytes || 0) || devSumTotal || item.tot || 0;
		var sumDD = sumObj.direct_dn != null ? Number(sumObj.direct_dn) : (devSumTotal > 0 ? devSumDD : item.dd);
		var sumDU = sumObj.direct_up != null ? Number(sumObj.direct_up) : (devSumTotal > 0 ? devSumDU : item.du);
		var sumPD = honkOn ? (sumObj.proxy_dn != null ? Number(sumObj.proxy_dn) : (devSumTotal > 0 ? devSumPD : item.pd)) : 0;
		var sumPU = honkOn ? (sumObj.proxy_up != null ? Number(sumObj.proxy_up) : (devSumTotal > 0 ? devSumPU : item.pu)) : 0;
		var topDev = null;
		devs.forEach(function(d) { if (!topDev || d.total > topDev.total) topDev = d; });
		var sortKey = this.trendDrawerSort || 'total';
		var maxDevTotal = Math.max(1, devs.reduce(function(m, d) { return Math.max(m, d.total); }, 0)), shareBase = Math.max(1, devSumTotal || bucketTotal);
		this._trendDrawerComputed = { devs: devs, shareBase: shareBase, maxDevTotal: maxDevTotal, honkOn: honkOn };

		var kpiCards = [
			'<div class="ztd-kpi"><span class="zora-kpi-lbl">' + Ltxt('时段总计', 'Bucket Total') + '</span><span class="zora-kpi-val">' + fmtBytes(bucketTotal) + '</span><span class="zora-kpi-sub">' + Ltxt(devs.length + ' 台有流量设备', devs.length + ' active clients') + '</span></div>',
			'<div class="ztd-kpi"><span class="zora-kpi-lbl"><span class="cbd-dot is-direct"></span>' + T('common.direct') + '</span><span class="zora-kpi-val">' + fmtBytes(sumDD + sumDU) + '</span><span class="zora-kpi-sub">' + Ltxt('下', 'Dn ') + fmtBytes(sumDD) + Ltxt(' · 上', ' · Up ') + fmtBytes(sumDU) + '</span></div>',
			'<div class="ztd-kpi"><span class="zora-kpi-lbl"><span class="cbd-dot is-proxy"></span>' + T('common.proxy') + '</span><span class="zora-kpi-val">' + (honkOn ? fmtBytes(sumPD + sumPU) : T('common.disabled')) + '</span><span class="zora-kpi-sub">' + (honkOn ? (Ltxt('下', 'Dn ') + fmtBytes(sumPD) + Ltxt(' · 上', ' · Up ') + fmtBytes(sumPU)) : Ltxt('纯直连模式', 'Direct-only')) + '</span></div>',
			'<div class="ztd-kpi"><span class="zora-kpi-lbl">' + Ltxt('最大消耗终端', 'Top Client') + '</span><span class="zora-kpi-val">' + esc(topDev ? topDev.name : Ltxt('暂无', 'None')) + '</span><span class="zora-kpi-sub">' + (topDev ? (fmtBytes(topDev.total) + ' (' + Math.round(topDev.total * 100 / shareBase) + '%)') : '--') + '</span></div>'
		];
		var kpiHtml = hRow('ztd-kpi-grid tabular', kpiCards, { id: 'zora-td-kpi' });
		var sortHtml = hRow('ztd-sort-row', [
			hRow('seg-control zora-mini-seg', [['total', Ltxt('总量', 'Total')], ['proxy', Ltxt('代理', 'Proxy')], ['direct', Ltxt('直连', 'Direct')]].map(function(o) {
				var on = sortKey === o[0];
				return hBtn('seg-btn' + (on ? ' is-active' : ''), esc(o[1]), { role: 'tab', 'aria-selected': String(on), 'data-td-sort': o[0] });
			}), { role: 'tablist', 'aria-label': Ltxt('排序', 'Sort') })
		]);
		var subText = Ltxt('共 ' + devs.length + ' 台活跃终端', devs.length + ' active clients');

		if (hasDataShell) {
			patchHeader(subText);
			kpiEl.innerHTML = kpiCards.join('');
			kpiEl.style.opacity = '';
			box.querySelectorAll('[data-td-sort]').forEach(function(b) {
				var on = (b.getAttribute('data-td-sort') || 'total') === sortKey;
				b.classList.toggle('is-active', on);
				b.setAttribute('aria-selected', String(on));
			});
			syncSegSlidersSafe(box);
			this._renderTrendDrawerList(true);
			return;
		}

		if (headEl) {
			patchHeader(subText);
			var skel = box.querySelector('.ztd-skel-wrap');
			if (skel) skel.remove();
			box.insertAdjacentHTML('beforeend', kpiHtml + sortHtml + '<div class="ztd-dev-list" id="zora-td-list"></div>');
		} else {
			box.innerHTML = headerHtml(subText) + kpiHtml + sortHtml + '<div class="ztd-dev-list" id="zora-td-list"></div>';
			box.setAttribute('data-td-lang', langKey);
			bindHeaderEvents();
		}
		bindSortEvents();
		syncSegSlidersSafe(box);
		this._renderTrendDrawerList(true);
	},

	_renderTrendDrawerList: function(resetScroll) {
		var listEl = dom.byId('zora-td-list'), comp = this._trendDrawerComputed;
		if (!listEl || !comp) return;
		var self = this, honkOn = comp.honkOn, shareBase = comp.shareBase, maxDevTotal = comp.maxDevTotal;
		var sortKey = this.trendDrawerSort || 'total';
		var devs = comp.devs.slice().sort(function(a, b) {
			return sortKey === 'proxy' ? ((b.proxy - a.proxy) || (b.total - a.total)) : (sortKey === 'direct' ? ((b.direct - a.direct) || (b.total - a.total)) : (b.total - a.total));
		});
		listEl.innerHTML = devs.length ? devs.map(function(d, i) {
			var sharePct = Math.round(d.total * 100 / shareBase), fillPct = d.total > 0 ? Math.max(8, Math.min(100, Math.round(Math.pow(d.total / maxDevTotal, 0.45) * 100))) : 0;
			var segSum = d.direct_dn + d.direct_up + (honkOn ? (d.proxy_dn + d.proxy_up) : 0);
			var mkSeg = function(cls, v) { return (segSum > 0 && v > 0) ? ('<span class="' + cls + '" style="width:' + (v * 100 / segSum).toFixed(2) + '%"></span>') : ''; };
			var tdTip = T('common.direct') + ' ↓' + fmtBytes(d.direct_dn) + ' ↑' + fmtBytes(d.direct_up) + (honkOn ? (' · ' + T('common.proxy') + ' ↓' + fmtBytes(d.proxy_dn) + ' ↑' + fmtBytes(d.proxy_up)) : '');
			return hRow('ztd-dev-row zora-drawer-card is-interactive', [
				hRow('ztd-dev-top', [zicons.deviceBadgeHTML(self.devInfoFor(d), 28), '<div class="ztd-dev-id"><div class="ztd-dev-name-row"><span class="ztd-dev-name">' + esc(d.name) + '</span>' + ingressTagHtml(d) + '</div><span class="ztd-dev-ip mono">' + esc(d.ip || d.mac || '—') + '</span></div>', '<span class="badge-pill is-accent tabular">' + sharePct + '%</span>', '<strong class="ztd-dev-total tabular">' + fmtBytes(d.total) + '</strong>']),
				'<div class="luminous-track is-slim" aria-hidden="true"><div class="luminous-fill" style="width:' + fillPct + '%">' + mkSeg('seg-dd', d.direct_dn) + mkSeg('seg-du', d.direct_up) + (honkOn ? (mkSeg('seg-pd', d.proxy_dn) + mkSeg('seg-pu', d.proxy_up)) : '') + '</div></div>',
				'<div class="ztd-dev-meta tabular" title="' + esc(tdTip) + '"><span class="cbd-item"><span class="cbd-dot is-direct"></span>' + T('common.direct') + ' <strong>' + fmtBytes(d.direct) + '</strong></span>' +
				(honkOn ? '<span class="cbd-item"><span class="cbd-dot is-proxy"></span>' + T('common.proxy') + ' <strong>' + fmtBytes(d.proxy) + '</strong></span>' : '') +
				'<span class="cbd-io mono">↓ ' + esc(fmtBytesCompact(d.direct_dn + (honkOn ? d.proxy_dn : 0))) + ' · ↑ ' + esc(fmtBytesCompact(d.direct_up + (honkOn ? d.proxy_up : 0))) + '</span></div>'
			], { role: 'button', tabindex: '0', 'data-td-idx': i, 'data-td-ip': d.ip, 'data-td-mac': d.mac });
		}).join('') : '<div class="clients-empty">' + Ltxt('该时段暂无设备流量记录', 'No client traffic in this bucket') + '</div>';
		listEl.style.opacity = '';
		if (resetScroll) listEl.scrollTop = 0;
		listEl.querySelectorAll('.ztd-dev-row').forEach(function(row) {
			bindActivate(row, function() {
				var rIdx = Number(row.getAttribute('data-td-idx'));
				self.openInspector(row.getAttribute('data-td-ip') || '', row.getAttribute('data-td-mac') || '', false, (!isNaN(rIdx) && devs[rIdx]) ? devs[rIdx] : null);
			});
		});
	},

	closeTrendDrawer: function(alsoCloseScrim) {
		this.trendDrawerIdx = null; this._trendDrawerSeq++;
		if (this.trendDrawerEl) this.trendDrawerEl.classList.remove('is-open');
		if (alsoCloseScrim) { var scrim = dom.byId('zora-scrim'); if (scrim) scrim.classList.remove('is-open'); document.body.classList.remove('zora-overlay-lock'); }
	}
});
