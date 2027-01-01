'use strict';
'require baseclass';
'require zora.dom as dom';
'require zora.i18n as zi18n';
'require zora.rpc as zrpc';
'require zora.overview.format as F';

var esc = dom.esc, asArr = dom.asArr, safeCall = zrpc.safeCall, toast = zrpc.toast;
var Ltxt = F.Ltxt;

function mkSwitchHtml(id, on, extraAttrs) {
	return '<button type="button" class="zora-switch" role="switch"' +
		(id ? (' id="' + esc(id) + '"') : '') +
		' aria-checked="' + (on ? 'true' : 'false') + '"' +
		(extraAttrs ? (' ' + extraAttrs) : '') + '></button>';
}

function mkSegHtml(groupAttr, items, curVal) {
	return '<div class="zora-cb-pills" ' + groupAttr + '>' + items.map(function(it) {
		var on = String(it.v) === String(curVal);
		return '<button type="button" class="micro-pill is-xs' + (on ? ' is-on' : '') + '" data-cb-val="' + esc(String(it.v)) + '" aria-pressed="' + (on ? 'true' : 'false') + '">' + esc(it.l) + '</button>';
	}).join('') + '</div>';
}

function buildBackShell(title, bodyHtml, footLabel, footAttr) {
	return '<div class="zora-cb-head">' +
			'<div class="zora-cb-head-l">' +
				'<span class="zora-cb-title">' + esc(title) + '</span>' +
				'<span class="badge-pill">' + esc(Ltxt('快捷设置', 'Quick')) + '</span>' +
			'</div>' +
			'<button type="button" class="btn-tactile is-xs zora-cb-done" data-cb-done="1">' + esc(Ltxt('完成', 'Done')) + '</button>' +
		'</div>' +
		'<div class="zora-cb-body">' + bodyHtml + '</div>' +
		'<div class="zora-cb-foot">' +
			'<button type="button" class="btn-ghost is-xs zora-cb-full-link" ' + footAttr + '>' + esc(footLabel) + ' →</button>' +
		'</div>';
}

return baseclass.extend({
	_cardSettingsSupported: function(widgetId) {
		return widgetId === 'dns_radar' || widgetId === 'events' || widgetId === 'wan_pulse' || widgetId === 'autodirect';
	},

	_bindCardSettingsGlobal: function() {
		if (this._cbGlobalBound) return;
		this._cbGlobalBound = true;
		var self = this;
		this._onCbPointerDown = function(ev) {
			var wid = self._openCardSettingsId;
			if (!wid) return;
			var card = self.cardEls && self.cardEls[wid];
			if (!card) { self.closeCardSettings(); return; }
			var t = ev && ev.target;
			if (t && card.contains(t)) return;
			// Protect unsaved typed text inside an open text input from accidental outside-click dismissal.
			var back = card.querySelector('.zora-card-back');
			if (back) {
				var inputs = back.querySelectorAll('input[type="text"], input:not([type])');
				for (var i = 0; i < inputs.length; i++) {
					if (String(inputs[i].value || '').trim().length > 0) return;
				}
			}
			self.closeCardSettings();
		};
		this._onCbKeyDown = function(ev) {
			if (ev && ev.key === 'Escape' && self._openCardSettingsId) {
				ev.stopPropagation();
				self.closeCardSettings();
			}
		};
		if (typeof document !== 'undefined' && document.addEventListener) {
			document.addEventListener('pointerdown', this._onCbPointerDown, true);
			document.addEventListener('keydown', this._onCbKeyDown, true);
		}
	},

	_unbindCardSettingsGlobal: function() {
		if (!this._cbGlobalBound) return;
		this._cbGlobalBound = false;
		if (typeof document !== 'undefined' && document.removeEventListener) {
			if (this._onCbPointerDown) document.removeEventListener('pointerdown', this._onCbPointerDown, true);
			if (this._onCbKeyDown) document.removeEventListener('keydown', this._onCbKeyDown, true);
		}
		this._onCbPointerDown = null;
		this._onCbKeyDown = null;
	},

	_syncCardGearState: function(widgetId, open) {
		var card = this.cardEls && this.cardEls[widgetId];
		if (!card) return;
		var btn = card.querySelector('[data-card-settings="' + widgetId + '"]');
		if (btn) {
			btn.setAttribute('aria-expanded', open ? 'true' : 'false');
			btn.classList.toggle('is-active', !!open);
		}
	},

	toggleCardSettings: function(widgetId) {
		if (!this._cardSettingsSupported(widgetId)) return false;
		if (this._openCardSettingsId === widgetId) {
			this.closeCardSettings();
			return false;
		}
		this.openCardSettings(widgetId);
		return true;
	},

	closeCardSettings: function() {
		var wid = this._openCardSettingsId;
		this._openCardSettingsId = null;
		this._cbReqSeq = (this._cbReqSeq || 0) + 1;
		this._unbindCardSettingsGlobal();
		if (!wid) return;
		var card = this.cardEls && this.cardEls[wid];
		this._syncCardGearState(wid, false);
		if (!card) return;
		card.classList.remove('is-settings-open');
		var back = card.querySelector('.zora-card-back');
		if (back) {
			back.setAttribute('aria-hidden', 'true');
			back.hidden = true;
		}
	},

	openCardSettings: function(widgetId) {
		if (this.editMode || !this._cardSettingsSupported(widgetId)) return;
		var card = this.cardEls && this.cardEls[widgetId];
		if (!card) return;
		if (this._openCardSettingsId && this._openCardSettingsId !== widgetId) {
			this.closeCardSettings();
		}
		this._openCardSettingsId = widgetId;
		var reqSeq = (this._cbReqSeq = (this._cbReqSeq || 0) + 1);

		var back = card.querySelector('.zora-card-back');
		if (!back) {
			back = document.createElement('div');
			back.className = 'zora-card-back';
			back.setAttribute('role', 'region');
			card.appendChild(back);
		}
		var meta = zrpc.getWidgetMeta(widgetId) || { title: widgetId };
		back.setAttribute('aria-label', meta.title + ' ' + Ltxt('快捷设置', 'Quick Settings'));
		back.hidden = false;
		back.setAttribute('aria-hidden', 'false');
		back.innerHTML = buildBackShell(
			meta.title,
			'<div class="zora-cb-loading">' + esc(Ltxt('正在加载设置…', 'Loading settings…')) + '</div>',
			Ltxt('全部高级设置', 'Full Settings'),
			'data-cb-jump="' + esc(widgetId === 'wan_pulse' ? 'appearance' : (widgetId === 'autodirect' ? 'modules' : 'guard')) + '"'
		);
		this._bindCardBackCommon(back);
		// Flush display:none -> flex so the 180ms cross-fade + scale transition runs cleanly.
		void back.offsetWidth;
		card.classList.add('is-settings-open');
		this._syncCardGearState(widgetId, true);
		this._bindCardSettingsGlobal();

		if (widgetId === 'dns_radar') this._mountDnsCardSettings(back, meta.title, reqSeq);
		else if (widgetId === 'events') this._mountEventsCardSettings(back, meta.title, reqSeq);
		else if (widgetId === 'wan_pulse') this._mountWanPulseCardSettings(back, meta.title, reqSeq);
		else if (widgetId === 'autodirect') this._mountAutoDirectCardSettings(back, meta.title, reqSeq);
	},

	_bindCardBackCommon: function(back) {
		var self = this;
		var doneBtn = back.querySelector('[data-cb-done]');
		if (doneBtn) doneBtn.addEventListener('click', function() { self.closeCardSettings(); });
		var jumpBtn = back.querySelector('[data-cb-jump]');
		if (jumpBtn) {
			jumpBtn.addEventListener('click', function() {
				var sec = jumpBtn.getAttribute('data-cb-jump') || 'guard';
				var anchor = jumpBtn.getAttribute('data-cb-anchor') || '';
				var modCfg = jumpBtn.getAttribute('data-cb-mod') || '';
				self.closeCardSettings();
				if (modCfg) window.__zoraPendingModuleConfig = modCfg;
				if (anchor) window._zoraSettingsAnchor = anchor;
				self.switchSurface('settings', false, sec);
				if (anchor) window.dispatchEvent(new CustomEvent('zora:settings-anchor', { detail: { id: anchor } }));
			});
		}
	},

	/* ======================================================================
	   Pilot 1: Domains (dns_radar) — AdBlock toggle, Snooze, Quick Block, Poll
	   ====================================================================== */
	_mountDnsCardSettings: function(back, title, reqSeq) {
		var self = this;
		var statusP = (typeof zrpc.callAdguardStatus === 'function') ? safeCall(zrpc.callAdguardStatus()) : Promise.resolve({});
		statusP.then(function(ag) {
			if (self._cbReqSeq !== reqSeq || self._openCardSettingsId !== 'dns_radar') return;
			ag = ag || {};
			var featOff = (ag.feature_enabled === false);
			var enabled = (ag.enabled !== false) && !featOff;
			var paused = !!ag.paused;
			var cnt = Number(ag.count || 0);
			var pollSec = (typeof zrpc.getDnsPollSec === 'function') ? zrpc.getDnsPollSec() : 3;
			var statusNote = featOff
				? Ltxt('模块已在「系统 → 功能模块」中停用', 'Module disabled in System → Modules')
				: (paused ? Ltxt('已临时暂停，点击右侧可立即恢复', 'Temporarily paused — click Resume to restore')
				: (enabled ? Ltxt('已生效 · ' + cnt.toLocaleString() + ' 条屏蔽规则', 'Active · ' + cnt.toLocaleString() + ' rules') : Ltxt('已关闭（规则保留）', 'Disabled (rules kept)')));

			var body =
				'<div class="zora-cb-row">' +
					'<div class="zora-cb-row-l"><strong>' + esc(Ltxt('DNS 广告防护', 'DNS Ad Protection')) + '</strong><span class="zora-cb-sub" id="zora-cb-dns-sub">' + esc(statusNote) + '</span></div>' +
					mkSwitchHtml('zora-cb-dns-sw', enabled, featOff ? 'disabled' : '') +
				'</div>' +
				'<div class="zora-cb-row is-col">' +
					'<span class="zora-cb-lbl">' + esc(Ltxt('临时暂停 (到期自动恢复)', 'Temporary Snooze')) + '</span>' +
					'<div class="zora-cb-pills">' +
						[{ s: 300, l: Ltxt('5 分钟', '5m') }, { s: 900, l: Ltxt('15 分钟', '15m') }, { s: 1800, l: Ltxt('30 分钟', '30m') }, { s: 7200, l: Ltxt('2 小时', '2h') }].map(function(p) {
							return '<button type="button" class="micro-pill is-xs" data-cb-dns-pause="' + p.s + '"' + (featOff ? ' disabled' : '') + '>' + esc(p.l) + '</button>';
						}).join('') +
						(paused ? '<button type="button" class="micro-pill is-xs is-live" data-cb-dns-pause="0"' + (featOff ? ' disabled' : '') + '>' + esc(Ltxt('立即恢复', 'Resume')) + '</button>' : '') +
					'</div>' +
				'</div>' +
				'<div class="zora-cb-row is-col">' +
					'<span class="zora-cb-lbl">' + esc(Ltxt('快速屏蔽域名', 'Quick Block Domain')) + '</span>' +
					'<div class="zora-cb-inline">' +
						'<input type="text" class="zora-input mono" id="zora-cb-dns-in" placeholder="' + esc(Ltxt('如 ads.example.com', 'e.g. ads.example.com')) + '"' + (featOff ? ' disabled' : '') + '>' +
						'<button type="button" class="btn-tactile is-xs is-primary" id="zora-cb-dns-add"' + (featOff ? ' disabled' : '') + '>+ ' + esc(Ltxt('屏蔽', 'Block')) + '</button>' +
					'</div>' +
				'</div>' +
				'<div class="zora-cb-row">' +
					'<span class="zora-cb-lbl">' + esc(Ltxt('卡片刷新频率', 'Refresh Interval')) + '</span>' +
					mkSegHtml('id="zora-cb-dns-poll"', [
						{ v: 0, l: Ltxt('关', 'Off') }, { v: 1, l: '1s' }, { v: 3, l: '3s' }, { v: 10, l: '10s' }
					], pollSec) +
				'</div>';

			back.innerHTML = buildBackShell(title, body, Ltxt('规则库、白名单与完整 DNS 设置', 'Filter Lists, Allowlist & Full DNS Settings'), 'data-cb-jump="guard"');
			self._bindCardBackCommon(back);

			var sw = back.querySelector('#zora-cb-dns-sw');
			if (sw) {
				sw.addEventListener('click', function() {
					if (sw.disabled) return;
					var prev = sw.getAttribute('aria-checked') === 'true', next = !prev;
					sw.disabled = true;
					sw.setAttribute('aria-checked', String(next));
					zrpc.callDomainToggle(next ? '1' : '0').then(function() {
						if (self.dash) self.dash.adblock_enabled = next;
						toast(next ? Ltxt('DNS 广告防护已开启', 'DNS protection enabled') : Ltxt('DNS 广告防护已关闭', 'DNS protection disabled'), 'ok');
						if (self.zwidgets && typeof self.zwidgets.refreshDnsRadar === 'function') self.zwidgets.refreshDnsRadar(true);
						self._mountDnsCardSettings(back, title, self._cbReqSeq);
					}).catch(function(err) {
						sw.setAttribute('aria-checked', String(prev));
						toast((err && err.message) || Ltxt('切换失败', 'Toggle failed'), 'danger');
					}).finally(function() { sw.disabled = false; });
				});
			}
			back.querySelectorAll('[data-cb-dns-pause]').forEach(function(btn) {
				btn.addEventListener('click', function() {
					var sec = String(btn.getAttribute('data-cb-dns-pause') || '0');
					btn.disabled = true;
					zrpc.callDomainPause(sec).then(function() {
						toast(sec === '0' ? Ltxt('DNS 广告防护已恢复', 'DNS protection resumed') : Ltxt('已临时暂停 DNS 广告防护', 'DNS protection snoozed'), 'ok');
						if (self.zwidgets && typeof self.zwidgets.refreshDnsRadar === 'function') self.zwidgets.refreshDnsRadar(true);
						self._mountDnsCardSettings(back, title, self._cbReqSeq);
					}).catch(function(err) {
						toast((err && err.message) || Ltxt('操作失败', 'Action failed'), 'danger');
					}).finally(function() { btn.disabled = false; });
				});
			});
			var addBtn = back.querySelector('#zora-cb-dns-add'), domIn = back.querySelector('#zora-cb-dns-in');
			var submitDom = function() {
				var d = String((domIn && domIn.value) || '').trim();
				if (!d) return;
				if (addBtn) addBtn.disabled = true;
				zrpc.callDomainAdd(d, '').then(function() {
					if (domIn) domIn.value = '';
					toast(Ltxt('已屏蔽域名 ' + d, 'Blocked domain ' + d), 'ok');
					if (self.zwidgets && typeof self.zwidgets.refreshDnsRadar === 'function') self.zwidgets.refreshDnsRadar(true);
					self._mountDnsCardSettings(back, title, self._cbReqSeq);
				}).catch(function(err) {
					toast((err && err.message) || Ltxt('添加失败', 'Failed to block domain'), 'danger');
				}).finally(function() { if (addBtn) addBtn.disabled = false; });
			};
			if (addBtn) addBtn.addEventListener('click', submitDom);
			if (domIn) domIn.addEventListener('keydown', function(ev) { if (ev.key === 'Enter') { ev.preventDefault(); submitDom(); } });

			back.querySelectorAll('#zora-cb-dns-poll [data-cb-val]').forEach(function(btn) {
				btn.addEventListener('click', function() {
					var next = Number(btn.getAttribute('data-cb-val'));
					if (typeof zrpc.setDnsPollSec === 'function') zrpc.setDnsPollSec(next);
					back.querySelectorAll('#zora-cb-dns-poll [data-cb-val]').forEach(function(b) {
						var on = b === btn;
						b.classList.toggle('is-on', on);
						b.setAttribute('aria-pressed', on ? 'true' : 'false');
					});
					if (self.zwidgets && typeof self.zwidgets.syncDnsLiveTimer === 'function') self.zwidgets.syncDnsLiveTimer();
					toast(next === 0 ? Ltxt('已关闭域名自动刷新', 'Domains auto-refresh off') : Ltxt('域名刷新已设为每 ' + next + 's', 'Domains refresh set to ' + next + 's'), 'ok');
				});
			});
		});
	},

	/* ======================================================================
	   Pilot 2: Security (events) — Auto-Ban toggle, Sources, Threshold, Scan
	   ====================================================================== */
	_mountEventsCardSettings: function(back, title, reqSeq) {
		var self = this;
		safeCall(zrpc.callAutoGet()).then(function(a) {
			if (self._cbReqSeq !== reqSeq || self._openCardSettingsId !== 'events') return;
			a = a || {};
			var state = {
				enabled: !!a.enabled,
				threshold: Number(a.threshold) || 5,
				window: Number(a.window) || 600,
				ttl: a.ttl === 0 ? 0 : (Number(a.ttl) || 86400),
				ssh_password: a.ssh_password !== false,
				ssh_user: a.ssh_user !== false,
				web_auth: a.web_auth !== false
			};
			var saveAuto = function(msg) {
				return zrpc.callAutoSet(
					state.enabled ? '1' : '0',
					String(state.threshold),
					String(state.window),
					String(state.ttl),
					state.ssh_password ? '1' : '0',
					state.ssh_user ? '1' : '0',
					state.web_auth ? '1' : '0'
				).then(function() {
					toast(msg, 'ok');
				});
			};

			var body =
				'<div class="zora-cb-row">' +
					'<div class="zora-cb-row-l"><strong>' + esc(Ltxt('登录防爆破自动封禁', 'Login Auto-Ban')) + '</strong><span class="zora-cb-sub">' + esc(Ltxt('超阈值自动写入 inet zora_block', 'Auto-ban attackers into inet zora_block')) + '</span></div>' +
					mkSwitchHtml('zora-cb-ev-sw', state.enabled) +
				'</div>' +
				'<div class="zora-cb-row is-col">' +
					'<span class="zora-cb-lbl">' + esc(Ltxt('监测来源', 'Monitored Sources')) + '</span>' +
					'<div class="zora-cb-pills" id="zora-cb-ev-srcs">' +
						[
							{ k: 'ssh_password', l: Ltxt('SSH 密码错', 'SSH Bad Pass'), on: state.ssh_password },
							{ k: 'ssh_user', l: Ltxt('SSH 无效用户', 'SSH Bad User'), on: state.ssh_user },
							{ k: 'web_auth', l: Ltxt('LuCI 登录失败', 'LuCI Auth Fail'), on: state.web_auth }
						].map(function(s) {
							return '<button type="button" class="micro-pill is-xs' + (s.on ? ' is-on' : '') + '" data-cb-src="' + s.k + '" aria-pressed="' + (s.on ? 'true' : 'false') + '">' + esc(s.l) + '</button>';
						}).join('') +
					'</div>' +
				'</div>' +
				'<div class="zora-cb-row">' +
					'<span class="zora-cb-lbl">' + esc(Ltxt('失败阈值', 'Threshold')) + '</span>' +
					mkSegHtml('id="zora-cb-ev-thr"', [
						{ v: 3, l: '3' }, { v: 5, l: '5' }, { v: 10, l: '10' }, { v: 20, l: '20' }
					], state.threshold) +
				'</div>' +
				'<div class="zora-cb-row">' +
					'<span class="zora-cb-lbl">' + esc(Ltxt('封禁时长', 'Ban TTL')) + '</span>' +
					mkSegHtml('id="zora-cb-ev-ttl"', [
						{ v: 3600, l: Ltxt('1h', '1h') }, { v: 86400, l: Ltxt('24h', '24h') }, { v: 604800, l: Ltxt('7天', '7d') }, { v: 0, l: Ltxt('永久', 'Perm') }
					], state.ttl) +
				'</div>' +
				'<div class="zora-cb-actions">' +
					'<button type="button" class="btn-tactile is-xs" id="zora-cb-ev-scan">' + esc(Ltxt('立即扫描日志', 'Scan Logs Now')) + '</button>' +
				'</div>';

			back.innerHTML = buildBackShell(title, body, Ltxt('IP 封禁、信任代理与完整安全设置', 'IP Blocklist, Trusted Proxies & Full Guard'), 'data-cb-jump="guard"');
			self._bindCardBackCommon(back);

			var sw = back.querySelector('#zora-cb-ev-sw');
			if (sw) {
				sw.addEventListener('click', function() {
					var prev = state.enabled;
					state.enabled = !prev;
					sw.disabled = true;
					sw.setAttribute('aria-checked', String(state.enabled));
					saveAuto(state.enabled ? Ltxt('已开启自动封禁', 'Auto-ban enabled') : Ltxt('已关闭自动封禁', 'Auto-ban disabled'))
						.catch(function(err) { state.enabled = prev; sw.setAttribute('aria-checked', String(prev)); toast((err && err.message) || Ltxt('保存失败', 'Save failed'), 'danger'); })
						.finally(function() { sw.disabled = false; });
				});
			}
			back.querySelectorAll('#zora-cb-ev-srcs [data-cb-src]').forEach(function(btn) {
				btn.addEventListener('click', function() {
					var k = btn.getAttribute('data-cb-src');
					var prev = !!state[k];
					state[k] = !prev;
					btn.classList.toggle('is-on', state[k]);
					btn.setAttribute('aria-pressed', state[k] ? 'true' : 'false');
					saveAuto(Ltxt('检测来源已更新', 'Detection sources updated')).catch(function(err) {
						state[k] = prev;
						btn.classList.toggle('is-on', prev);
						btn.setAttribute('aria-pressed', prev ? 'true' : 'false');
						toast((err && err.message) || Ltxt('保存失败', 'Save failed'), 'danger');
					});
				});
			});
			var bindSeg = function(sel, prop, label) {
				back.querySelectorAll(sel + ' [data-cb-val]').forEach(function(btn) {
					btn.addEventListener('click', function() {
						var prev = state[prop], next = Number(btn.getAttribute('data-cb-val'));
						state[prop] = next;
						back.querySelectorAll(sel + ' [data-cb-val]').forEach(function(b) {
							var on = b === btn;
							b.classList.toggle('is-on', on);
							b.setAttribute('aria-pressed', on ? 'true' : 'false');
						});
						saveAuto(label).catch(function(err) { state[prop] = prev; toast((err && err.message) || Ltxt('保存失败', 'Save failed'), 'danger'); });
					});
				});
			};
			bindSeg('#zora-cb-ev-thr', 'threshold', Ltxt('失败阈值已保存', 'Threshold saved'));
			bindSeg('#zora-cb-ev-ttl', 'ttl', Ltxt('封禁时长已保存', 'Ban TTL saved'));

			var scanBtn = back.querySelector('#zora-cb-ev-scan');
			if (scanBtn) {
				scanBtn.addEventListener('click', function() {
					scanBtn.disabled = true;
					zrpc.callScan().then(function(res) {
						var banned = (res && res.banned) || [];
						toast(banned.length ? Ltxt('新封禁 ' + banned.length + ' 个地址', 'Banned ' + banned.length + ' attacker(s)') : Ltxt('扫描完成，未发现新攻击源', 'Scan complete, no new attackers'), 'ok');
						if (typeof self.fetchSlowDashboard === 'function') self.fetchSlowDashboard(true).then(function() { self.updateEventsCard(); });
					}).catch(function(err) { toast((err && err.message) || Ltxt('扫描失败', 'Scan failed'), 'danger'); })
						.finally(function() { scanBtn.disabled = false; });
				});
			}
		});
	},

	/* ======================================================================
	   Pilot 3: Latency (wan_pulse) — Probe Cadence, Mode, Active Probes
	   ====================================================================== */
	_mountWanPulseCardSettings: function(back, title, reqSeq) {
		if (this._cbReqSeq !== reqSeq || this._openCardSettingsId !== 'wan_pulse') return;
		var self = this;
		var probeSec = (typeof zrpc.getSiteProbeSec === 'function') ? zrpc.getSiteProbeSec() : 30;
		var wpMode = (this.zwidgets && this.zwidgets._wpMode) || 'all';
		var customProbes = (typeof zrpc.getSiteProbes === 'function') ? zrpc.getSiteProbes() : null;
		var probeChips = (Array.isArray(customProbes) && customProbes.length)
			? customProbes.slice(0, 8).map(function(p) { return '<span class="zora-chip">' + esc((p && (p.name || p.host)) || String(p)) + '</span>'; }).join('')
			: '<span class="zora-cb-sub">' + esc(Ltxt('使用内置默认站点（Google / GitHub / Apple / 百度等）', 'Using built-in default probe targets')) + '</span>';

		var body =
			'<div class="zora-cb-row">' +
				'<span class="zora-cb-lbl">' + esc(Ltxt('站点测速周期', 'Site Probe Cadence')) + '</span>' +
				mkSegHtml('id="zora-cb-wp-cadence"', [
					{ v: 0, l: Ltxt('关', 'Off') }, { v: 15, l: '15s' }, { v: 30, l: '30s' }, { v: 60, l: '60s' }
				], probeSec) +
			'</div>' +
			'<div class="zora-cb-row">' +
				'<span class="zora-cb-lbl">' + esc(Ltxt('曲线显示模式', 'Series Mode')) + '</span>' +
				mkSegHtml('id="zora-cb-wp-mode"', [
					{ v: 'all', l: Ltxt('全部', 'All') }, { v: 'proxy', l: Ltxt('仅代理', 'Proxy') }, { v: 'direct', l: Ltxt('仅直连', 'Direct') }
				], wpMode) +
			'</div>' +
			'<div class="zora-cb-row is-col">' +
				'<span class="zora-cb-lbl">' + esc(Ltxt('当前探测目标', 'Active Probe Targets')) + '</span>' +
				'<div class="zora-chip-list">' + probeChips + '</div>' +
			'</div>' +
			'<div class="zora-cb-actions">' +
				'<button type="button" class="btn-tactile is-xs" id="zora-cb-wp-probe-now">' + esc(Ltxt('立即测速', 'Probe Now')) + '</button>' +
				(Array.isArray(customProbes) && customProbes.length ? '<button type="button" class="btn-ghost is-xs" id="zora-cb-wp-reset">' + esc(Ltxt('恢复默认站点', 'Reset Defaults')) + '</button>' : '') +
			'</div>';

		back.innerHTML = buildBackShell(title, body, Ltxt('自定义探测站点与外观设置', 'Custom Probe Targets & Appearance'), 'data-cb-jump="appearance"');
		this._bindCardBackCommon(back);

		back.querySelectorAll('#zora-cb-wp-cadence [data-cb-val]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				var sec = Number(btn.getAttribute('data-cb-val'));
				if (typeof zrpc.setSiteProbeSec === 'function') zrpc.setSiteProbeSec(sec);
				back.querySelectorAll('#zora-cb-wp-cadence [data-cb-val]').forEach(function(b) {
					var on = b === btn;
					b.classList.toggle('is-on', on);
					b.setAttribute('aria-pressed', on ? 'true' : 'false');
				});
				toast(sec === 0 ? Ltxt('已关闭站点延迟探测', 'Site latency probing off') : Ltxt('站点测速周期已设为 ' + sec + 's', 'Site probe cadence set to ' + sec + 's'), 'ok');
			});
		});
		back.querySelectorAll('#zora-cb-wp-mode [data-cb-val]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				var mode = btn.getAttribute('data-cb-val') || 'all';
				if (self.zwidgets && typeof self.zwidgets._setWpMode === 'function') self.zwidgets._setWpMode(mode);
				back.querySelectorAll('#zora-cb-wp-mode [data-cb-val]').forEach(function(b) {
					var on = b === btn;
					b.classList.toggle('is-on', on);
					b.setAttribute('aria-pressed', on ? 'true' : 'false');
				});
			});
		});
		var probeNow = back.querySelector('#zora-cb-wp-probe-now');
		if (probeNow) {
			probeNow.addEventListener('click', function() {
				if (self.zwidgets && typeof self.zwidgets.probeAllSites === 'function') {
					self.zwidgets.probeAllSites();
					toast(Ltxt('已触发全站点延迟探测', 'Triggered site latency probe'), 'ok');
				} else if (self.zwidgets && typeof self.zwidgets.updateWanPulse === 'function') {
					self.zwidgets.updateWanPulse();
					toast(Ltxt('已刷新延迟数据', 'Latency data refreshed'), 'ok');
				}
			});
		}
		var resetBtn = back.querySelector('#zora-cb-wp-reset');
		if (resetBtn) {
			resetBtn.addEventListener('click', function() {
				if (typeof zrpc.setSiteProbes === 'function') zrpc.setSiteProbes(null, false, true);
				toast(Ltxt('已恢复默认探测站点', 'Restored default probe targets'), 'ok');
				self._mountWanPulseCardSettings(back, title, self._cbReqSeq);
			});
		}
	},

	/* ======================================================================
	   Pilot 4: Direct (autodirect) — Enabled toggle, Run Hour, Preview & Run
	   ====================================================================== */
	_mountAutoDirectCardSettings: function(back, title, reqSeq) {
		var self = this;
		safeCall(zrpc.callAutoDirectView()).then(function(d) {
			if (self._cbReqSeq !== reqSeq || self._openCardSettingsId !== 'autodirect') return;
			d = d || {};
			var c = (d.config && typeof d.config === 'object') ? d.config : {};
			var enabled = (d.enabled !== undefined) ? !!d.enabled : (c.enabled !== false);
			var runHour = (c.run_hour !== undefined) ? Number(c.run_hour) : 2;
			var writable = (d.writable !== false);
			var modeNote = writable
				? Ltxt('每日定时检测兜底代理域名，可直连自动写入', 'Daily check promotes reachable fallback domains to Direct')
				: Ltxt('当前为只读/待挂载状态，可在模块配置查看挂载指引', 'Read-only / unmounted — open full config for mount guide');

			var body =
				'<div class="zora-cb-row">' +
					'<div class="zora-cb-row-l"><strong>' + esc(Ltxt('每日自动直连巡检', 'Daily Auto-Direct Patrol')) + '</strong><span class="zora-cb-sub">' + esc(modeNote) + '</span></div>' +
					mkSwitchHtml('zora-cb-ad-sw', enabled) +
				'</div>' +
				'<div class="zora-cb-row">' +
					'<span class="zora-cb-lbl">' + esc(Ltxt('每日巡检时间', 'Daily Run Hour')) + '</span>' +
					mkSegHtml('id="zora-cb-ad-hour"', [
						{ v: 2, l: '02:00' }, { v: 3, l: '03:00' }, { v: 4, l: '04:00' }, { v: 6, l: '06:00' }
					], runHour) +
				'</div>' +
				'<div class="zora-cb-actions">' +
					'<button type="button" class="btn-tactile is-xs" id="zora-cb-ad-dry">' + esc(Ltxt('模拟预览 (仅检测)', 'Preview (Dry-Run)')) + '</button>' +
					'<button type="button" class="btn-tactile is-xs is-primary" id="zora-cb-ad-run"' + (writable ? '' : ' disabled') + '>' + esc(Ltxt('立即巡检', 'Run Patrol Now')) + '</button>' +
				'</div>';

			back.innerHTML = buildBackShell(title, body, Ltxt('规则阈值、排除域名与完整模块配置', 'Thresholds, Excluded Domains & Full Config'), 'data-cb-jump="modules" data-cb-mod="zora.autodirect"');
			self._bindCardBackCommon(back);

			var sw = back.querySelector('#zora-cb-ad-sw');
			if (sw) {
				sw.addEventListener('click', function() {
					var prev = sw.getAttribute('aria-checked') === 'true', next = !prev;
					sw.disabled = true;
					sw.setAttribute('aria-checked', String(next));
					zrpc.callAutoDirectAct('set_enabled', next ? '1' : '0').then(function() {
						if (self.zwidgets && self.zwidgets.data && self.zwidgets.data.autodirect) self.zwidgets.data.autodirect.enabled = next;
						if (self.zwidgets && typeof self.zwidgets.updateAutoDirect === 'function') self.zwidgets.updateAutoDirect();
						toast(next ? Ltxt('已开启每日自动直连巡检', 'Auto-Direct patrol enabled') : Ltxt('已关闭每日自动直连巡检', 'Auto-Direct patrol disabled'), 'ok');
					}).catch(function(err) {
						sw.setAttribute('aria-checked', String(prev));
						toast((err && err.message) || Ltxt('切换失败', 'Toggle failed'), 'danger');
					}).finally(function() { sw.disabled = false; });
				});
			}
			back.querySelectorAll('#zora-cb-ad-hour [data-cb-val]').forEach(function(btn) {
				btn.addEventListener('click', function() {
					var hr = Number(btn.getAttribute('data-cb-val'));
					var payload = Object.assign({}, c, {
						enabled: sw ? (sw.getAttribute('aria-checked') === 'true') : enabled,
						run_hour: hr
					});
					zrpc.callAutoDirectAct('set_config', JSON.stringify(payload)).then(function() {
						c.run_hour = hr;
						back.querySelectorAll('#zora-cb-ad-hour [data-cb-val]').forEach(function(b) {
							var on = b === btn;
							b.classList.toggle('is-on', on);
							b.setAttribute('aria-pressed', on ? 'true' : 'false');
						});
						toast(Ltxt('巡检时间已设为 ' + (hr < 10 ? '0' : '') + hr + ':00', 'Run hour set to ' + (hr < 10 ? '0' : '') + hr + ':00'), 'ok');
					}).catch(function(err) { toast((err && err.message) || Ltxt('保存失败', 'Save failed'), 'danger'); });
				});
			});
			var dryBtn = back.querySelector('#zora-cb-ad-dry');
			if (dryBtn) {
				dryBtn.addEventListener('click', function() {
					dryBtn.disabled = true;
					zrpc.callAutoDirectAct('dry_run', '').then(function() {
						toast(Ltxt('已触发模拟检测，返回正面即可查看结果', 'Preview started — close to view results'), 'ok');
					}).catch(function(err) { toast((err && err.message) || Ltxt('模拟检测失败', 'Preview failed'), 'danger'); })
						.finally(function() { dryBtn.disabled = false; });
				});
			}
			var runBtn = back.querySelector('#zora-cb-ad-run');
			if (runBtn) {
				runBtn.addEventListener('click', function() {
					runBtn.disabled = true;
					zrpc.callAutoDirectAct('run', '').then(function() {
						toast(Ltxt('已开始后台自动直连巡检', 'Auto-Direct patrol started in background'), 'ok');
					}).catch(function(err) { toast((err && err.message) || Ltxt('启动失败', 'Start failed'), 'danger'); })
						.finally(function() { runBtn.disabled = !writable; });
				});
			}
		});
	}
});
