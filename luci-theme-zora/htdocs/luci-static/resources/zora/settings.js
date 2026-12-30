'use strict';
'require baseclass';
'require zora.dom as dom';
'require zora.i18n as zi18n';
'require zora.rpc as zrpc';
'require zora.ui_controls as zui';
'require zora.settings.shared as S';
'require zora.settings.appearance as tabAppearance';
'require zora.settings.guard as tabGuard';
'require zora.settings.feeds as tabFeeds';
'require zora.settings.qos as tabQos';
'require zora.settings.wg as tabWg';
'require zora.settings.notify as tabNotify';
'require zora.settings.system as tabSystem';
'require zora.settings.logs as tabLogs';

var esc = S.esc, triggerTransientAnim = S.triggerTransientAnim, safeCall = S.safeCall;
var L = S.L, zConfirm = S.zConfirm, callUpdateCheck = S.callUpdateCheck;
var getSections = S.getSections, normalizeSection = S.normalizeSection, normalizeLogsSubtab = S.normalizeLogsSubtab;

var SECTION_RENDERERS = {
	appearance: 'renderAppearance',
	guard: 'renderGuard',
	feeds: 'renderFeeds',
	qos: 'renderQos',
	wg: 'renderWg',
	notify: 'renderNotify',
	system: 'renderSystem',
	logs: 'renderLogs'
};

var TAB_MODULES = {
	appearance: tabAppearance,
	guard: tabGuard,
	feeds: tabFeeds,
	qos: tabQos,
	wg: tabWg,
	notify: tabNotify,
	system: tabSystem,
	logs: tabLogs
};

var settingsProto = {
	SECTIONS: getSections(),
	getSections: getSections,
	normalizeSection: normalizeSection,

	create: function(opts) {
		var self = Object.create(this);
		self.opts = opts || {}; self.section = normalizeSection(opts && opts.section); self.currentVersion = '4.4.0';
		self.cache = { devices: [], apps: [], wgConfigs: {} };
		self._ipCatSeq = 0; self._updPollTimer = null; self._geoipPollTimer = null; self._logsPollTimer = null; self._logsSearchTimer = null; self._logsReqSeq = 0;
		self._logsSubtab = 'events';
		self._logsState = { level: 'all', source: 'all', q: '', auto: false, debug: false, items: [], counts: {}, sources: {}, total: 0, limit: 200 };
		self._dnsLogReqSeq = 0; self._dnsLogSearchTimer = null;
		self._dnsLogState = { q: '', client: '', status: 'all', qtype: 'all', offset: 0, limit: 50, total: 0, matched: 0, max_rows: 2000, stats: {}, entries: [], running: true };
		self._flowLogReqSeq = 0; self._flowLogSearchTimer = null;
		self._flowLogState = { q: '', client: '', mode: 'all', app: '', offset: 0, limit: 50, total: 0, matched: 0, max_rows: 2000, stats: {}, entries: [], running: true };
		self.geoipData = {};
		self.caps = {};
		self.wallpaperMeta = null; self._wpFetched = false; self.rootEl = null; self.bodyEl = null; self.pillsEl = null;
		self._onOpenLogs = function(ev) {
			var d = (ev && ev.detail) || {};
			self.openLogsSubtab(d.subtab || d.tab || 'events');
		};
		self._onOpenSettings = function(ev) {
			var d = (ev && ev.detail) || {};
			var sec = normalizeSection(d.tab || d.section || 'appearance');
			if (d.anchor) window._zoraSettingsAnchor = (typeof d.anchor === 'string') ? { id: d.anchor } : d.anchor;
			if (d.focus) window.__zoraPendingSettingsFocus = String(d.focus);
			if (self.hostEl && !self.hostEl.hidden) {
				if (self.section !== sec) self.switchSection(sec, false);
				else { self._consumePendingAnchor(); self._consumePendingFocus(); }
			} else {
				window.dispatchEvent(new CustomEvent('zora:navigate', { detail: { sub: 'settings:' + sec } }));
				if (self.opts && typeof self.opts.onSectionChange === 'function') self.opts.onSectionChange(sec);
			}
		};
		window.addEventListener('zora:open-logs', self._onOpenLogs);
		window.addEventListener('zora:open-settings', self._onOpenSettings);
		return self;
	},

	getCaps: function() {
		if (this.caps && typeof this.caps === 'object' && Object.keys(this.caps).length) return this.caps;
		if (this.ov && this.ov.capabilities && typeof this.ov.capabilities === 'object') return this.ov.capabilities;
		return {};
	},

	openLogsSubtab: function(subtab) {
		var sub = normalizeLogsSubtab(subtab);
		window._zoraPendingLogsSubtab = sub;
		this._logsSubtab = sub;
		if (this.hostEl && !this.hostEl.hidden) {
			if (this.section !== 'logs') this.switchSection('logs', false);
			else this.switchLogsSubtab(sub);
		} else {
			window.dispatchEvent(new CustomEvent('zora:navigate', { detail: { sub: 'settings:logs' } }));
			if (this.opts && typeof this.opts.onSectionChange === 'function') this.opts.onSectionChange('logs');
		}
	},

	mount: function(hostEl, initialSection) {
		var self = this;
		this.hostEl = hostEl;
		this.section = normalizeSection(initialSection || this.section);
		if (!this._boundGlobalSync) {
			this._boundGlobalSync = true;
			var syncApp = function() { if (self.section === 'appearance' && self.bodyEl && self.hostEl && !self.hostEl.hidden) self.syncAppearanceSegments(); };
			var onPollChanged = function(ev) {
				syncApp();
				var k = ev && ev.detail && ev.detail.key;
				if (!k || k === 'evlog_poll_sec') self.syncLogsPollTimer();
			};
			window.addEventListener('zora:theme-changed', syncApp);
			window.addEventListener('zora:poll-changed', onPollChanged);
			window.addEventListener('zora:slow-poll-changed', syncApp);
			window.addEventListener('zora:wallpaper-changed', syncApp);
			window.addEventListener('zora:surface-changed', syncApp);
			window.addEventListener('zora:palette-changed', syncApp);
			window.addEventListener('zora:settings-anchor', function(ev) {
				var d = ev && ev.detail;
				if (d && d.id) window._zoraSettingsAnchor = d;
				if (self.hostEl && !self.hostEl.hidden) self._consumePendingAnchor();
			});
			window.addEventListener('zora:lang-changed', function() { if (self.hostEl && !self.hostEl.hidden) { self.buildShell(); self.switchSection(self.section, true); } });
			window.addEventListener('zora:subview-changed', function(ev) { if ((ev && ev.detail ? ev.detail : {}).sub !== 'settings') { self.stopLogsPoll(); self.stopGeoipPoll(); } });
		}
		if (!this._verFetched) {
			this._verFetched = true;
			safeCall(callUpdateCheck('0')).then(function(res) {
				if (res && res.current) {
					self.currentVersion = String(res.current);
					var sub = self.byId('zora-settings-sub');
					if (sub) sub.textContent = 'Zora v' + self.currentVersion + ' · OpenWrt';
				}
			});
		}
		this.buildShell();
		this.switchSection(this.section, true);
		return this.rootEl;
	},

	buildShell: function() {
		var self = this;
		this.hostEl.innerHTML = '';
		var backBtn = E('button', {
			type: 'button', 'class': 'btn-tactile', id: 'zora-settings-back',
			click: function() {
				var goBack = function() { self.stopLogsPoll(); self.stopGeoipPoll(); if (self.opts.onBack) self.opts.onBack(); };
				if (self.hasDirtyChanges()) {
					self.confirmDiscard(
						goBack,
						'当前页面有未保存的设置更改，确定放弃并返回总览吗？',
						'You have unsaved settings on this tab. Discard changes and return to Dashboard?',
						'放弃并返回',
						'Discard & Leave'
					);
					return;
				}
				goBack();
			}
		});
		backBtn.innerHTML = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="19" y1="12" x2="5" y2="12"/><polyline points="12 19 5 12 12 5"/></svg><span>' + esc(L('返回总览', 'Overview')) + '</span>';
		var header = E('header', { 'class': 'zora-settings-header bento-card' }, [
			E('div', { 'class': 'zora-settings-title-row' }, [
				backBtn,
				E('div', { 'class': 'zora-settings-heading' }, [
					E('h1', { 'class': 'zora-settings-title' }, L('Zora 设置', 'Zora Settings')),
					E('p', { 'class': 'zora-settings-sub', id: 'zora-settings-sub' }, 'Zora v' + (this.currentVersion || '4.4.0') + ' · OpenWrt')
				])
			]),
			this.pillsEl = E('nav', { 'class': 'zora-settings-pills', 'aria-label': L('设置分组', 'Settings sections') }, getSections().map(function(sec) {
				return E('button', {
					type: 'button', 'class': 'zora-ws-tab' + (sec.id === self.section ? ' is-active' : ''),
					'data-sec-id': sec.id, click: function() { self.switchSection(sec.id); }
				}, sec.label);
			}))
		]);
		this.bodyEl = E('div', { 'class': 'zora-settings-body', id: 'zora-settings-body' });
		if (!this.bodyEl._zoraDirtyBound) {
			this.bodyEl._zoraDirtyBound = true;
			var SKIP_DIRTY = { 'zora-g-ip-filter': 1, 'zora-evlog-q': 1, 'zora-dnslog-q': 1, 'zora-dnslog-qtype': 1, 'zora-flowlog-q': 1, 'zora-sig-search': 1, 'zora-wp-url-inp': 1, 'zora-geoip-custom-url': 1, 'zora-nt-type': 1, 'zora-nt-name': 1, 'zora-nt-url': 1, 'zora-nt-token': 1, 'zora-nt-chat': 1, 'zora-ad-excl-search': 1, 'zora-ad-excl-input': 1, 'zora-dp-name': 1, 'zora-dp-group': 1, 'zora-dp-url': 1, 'zora-ds-host': 1, 'zora-ds-port': 1, 'zora-ds-region': 1 };
			var DIRTY_SAVE_IDS = { 'zora-g-auto-save': 1, 'zora-q-game-save': 1, 'zora-wg-save-cfg': 1, 'zora-nt-events-save': 1, 'zora-ad-set-save': 1, 'zora-dg-save': 1, 'zora-ac-save': 1, 'zora-sp-save': 1, 'zora-geoip-save': 1 };
			var findCardSaveBtn = function(card) {
				if (!card || !card.querySelectorAll) return null;
				var btns = card.querySelectorAll('.btn-tactile.is-primary:not([disabled])');
				for (var i = 0; i < btns.length; i++) {
					if (btns[i].id && DIRTY_SAVE_IDS[btns[i].id]) return btns[i];
				}
				return null;
			};
			var markDirty = function(ev) {
				var t = ev.target;
				if (!t || !t.closest) return;
				var tag = (t.tagName || '').toLowerCase();
				if ((tag !== 'input' && tag !== 'select' && tag !== 'textarea') || t.type === 'search' || t.type === 'file' || SKIP_DIRTY[t.id]) return;
				var card = t.closest('.zora-set-card'), saveBtn = findCardSaveBtn(card);
				if (saveBtn) {
					saveBtn.classList.add('is-dirty');
					self.updateDirtyBar();
				}
			};
			this.bodyEl.addEventListener('input', markDirty);
			this.bodyEl.addEventListener('change', markDirty);
		}
		this.bodyEl.addEventListener('change', function(ev) {
			var inp = ev.target;
			if (!inp || inp.type !== 'checkbox' || !inp.closest) return;
			var pill = inp.closest('.zora-check-pill');
			if (pill) pill.classList.toggle('is-on', !!inp.checked);
		});
		var dirtyBar = E('div', { 'class': 'zora-dirty-bar', id: 'zora-dirty-bar', role: 'status', 'aria-live': 'polite', 'aria-hidden': 'true' }, [
			E('span', { 'class': 'zora-dirty-bar-dot', 'aria-hidden': 'true' }),
			E('span', { 'class': 'zora-dirty-bar-lbl', id: 'zora-dirty-bar-lbl' }, L('有未保存更改', 'Unsaved changes')),
			E('button', { type: 'button', 'class': 'btn-ghost is-sm', id: 'zora-dirty-bar-revert', click: function() { self.revertDirtyChanges(); } }, L('还原', 'Revert')),
			E('button', { type: 'button', 'class': 'btn-tactile is-primary is-sm', id: 'zora-dirty-bar-save', click: function() { self.saveDirtyCards(); } }, L('保存', 'Save'))
		]);
		this.rootEl = E('section', { 'class': 'zora-settings-shell' }, [header, this.bodyEl, dirtyBar]);
		this.hostEl.appendChild(this.rootEl);
	},

	byId: function(id) { return (this.hostEl && this.hostEl.querySelector('[id="' + id + '"]')) || dom.byId(id); },

	updateDirtyBar: function() {
		var bar = (this.rootEl && this.rootEl.querySelector ? this.rootEl.querySelector('#zora-dirty-bar') : null) || document.getElementById('zora-dirty-bar');
		if (!bar) return;
		var cards = [];
		if (this.bodyEl) {
			this.bodyEl.querySelectorAll('.btn-tactile.is-primary.is-dirty').forEach(function(btn) {
				var card = (btn.closest && btn.closest('.zora-set-card')) || btn;
				if (cards.indexOf(card) === -1) cards.push(card);
			});
		}
		var n = cards.length;
		var lbl = (bar.querySelector && bar.querySelector('.zora-dirty-bar-lbl')) || document.getElementById('zora-dirty-bar-lbl');
		if (n > 0) {
			if (lbl) lbl.textContent = L('有 ' + n + ' 张卡片未保存', n + ' unsaved card' + (n === 1 ? '' : 's'));
			bar.classList.add('is-open');
			bar.setAttribute('aria-hidden', 'false');
		} else {
			if (lbl) lbl.textContent = L('有未保存更改', 'Unsaved changes');
			bar.classList.remove('is-open');
			bar.setAttribute('aria-hidden', 'true');
		}
	},

	hasDirtyChanges: function() {
		return !!(this.bodyEl && this.bodyEl.querySelector('.btn-tactile.is-primary.is-dirty'));
	},

	clearDirtyMarks: function() {
		if (!this.bodyEl) return;
		this.bodyEl.querySelectorAll('.btn-tactile.is-primary.is-dirty').forEach(function(btn) { btn.classList.remove('is-dirty'); });
	},

	clearDirtyState: function() {
		this.clearDirtyMarks();
		this.updateDirtyBar();
	},

	confirmDiscard: function(onConfirm, msgZh, msgEn, okZh, okEn) {
		var self = this;
		return zConfirm(L(msgZh || '当前页面有未保存的设置更改，确定放弃吗？', msgEn || 'You have unsaved settings on this tab. Discard changes?'), {
			title: L('放弃未保存更改', 'Discard Unsaved Changes'),
			confirmText: L(okZh || '放弃更改', okEn || 'Discard'),
			danger: true
		}).then(function(ok) {
			if (!ok) return false;
			self.clearDirtyState();
			if (typeof onConfirm === 'function') onConfirm();
			return true;
		});
	},

	destroy: function() {
		if (this._colorPicker) { try { this._colorPicker.close(); } catch (e) {} this._colorPicker = null; }
		if (this._onOpenLogs) { window.removeEventListener('zora:open-logs', this._onOpenLogs); this._onOpenLogs = null; }
		if (this._dirtyObserver) { try { this._dirtyObserver.disconnect(); } catch (e) {} this._dirtyObserver = null; }
		if (this._updPollTimer) { clearInterval(this._updPollTimer); this._updPollTimer = null; }
		this.stopGeoipPoll();
		this.stopLogsPoll();
		this.clearDirtyState();
		var bar = (this.rootEl && this.rootEl.querySelector ? this.rootEl.querySelector('#zora-dirty-bar') : null) || document.getElementById('zora-dirty-bar');
		if (bar && bar.parentNode) bar.parentNode.removeChild(bar);
	},

	revertDirtyChanges: function() {
		var name = SECTION_RENDERERS[this.section];
		this.clearDirtyState();
		if (name && typeof this[name] === 'function') this[name](true);
	},

	saveDirtyCards: function() {
		if (this.bodyEl) {
			this.bodyEl.querySelectorAll('.btn-tactile.is-primary.is-dirty').forEach(function(btn) { if (!btn.disabled) btn.click(); });
		}
		this.updateDirtyBar();
	},

	_consumePendingAnchor: function() {
		var pending = window._zoraSettingsAnchor;
		if (!pending || !this.hostEl || this.hostEl.hidden) return;
		var targetId = typeof pending === 'string' ? pending : (pending && pending.id ? String(pending.id) : '');
		if (!targetId) return;
		var el = this.hostEl.querySelector('[id="' + targetId.replace(/"/g, '\\"') + '"]');
		if (!el) return;
		window._zoraSettingsAnchor = null;
		requestAnimationFrame(function() {
			try { el.scrollIntoView({ behavior: 'smooth', block: 'start' }); } catch (e) { try { el.scrollIntoView(); } catch (e2) {} }
			el.classList.remove('zora-anchor-flash');
			void el.offsetWidth;
			el.classList.add('zora-anchor-flash');
			setTimeout(function() { el.classList.remove('zora-anchor-flash'); }, 1800);
		});
	},

	_consumePendingFocus: function() {
		var focusId = window.__zoraPendingSettingsFocus;
		if (!focusId || !this.hostEl || this.hostEl.hidden) return;
		var safeId = String(focusId).replace(/"/g, '\\"');
		var el = this.hostEl.querySelector('[id="' + safeId + '"]') || document.getElementById(String(focusId));
		if (!el) return;
		window.__zoraPendingSettingsFocus = null;
		var wrap = (el.closest && el.closest('.zora-field, .switch-row, .zora-compact-row')) || el;
		requestAnimationFrame(function() {
			try { el.scrollIntoView({ behavior: 'smooth', block: 'center' }); } catch (e) { try { el.scrollIntoView(); } catch (e2) {} }
			try {
				if (!el.disabled && typeof el.focus === 'function') el.focus({ preventScroll: true });
			} catch (e) {
				try { if (!el.disabled && typeof el.focus === 'function') el.focus(); } catch (e2) {}
			}
			wrap.classList.remove('is-focus-pulse');
			void wrap.offsetWidth;
			wrap.classList.add('is-focus-pulse');
			setTimeout(function() { wrap.classList.remove('is-focus-pulse'); }, 1900);
		});
	},

	paintPreservingScroll: function(silent, paintFn) {
		var hadAnchor = !!(window._zoraSettingsAnchor || window.__zoraPendingSettingsFocus);
		if (!silent || hadAnchor) {
			paintFn();
			this._consumePendingAnchor();
			this._consumePendingFocus();
			return;
		}
		var prevScroll = window.scrollY || document.documentElement.scrollTop || 0;
		paintFn();
		window.scrollTo(0, prevScroll);
		if (window.requestAnimationFrame) {
			window.requestAnimationFrame(function() { window.scrollTo(0, prevScroll); });
		}
	},

	renderSection: function(sec, silent) {
		var name = SECTION_RENDERERS[sec];
		if (!name || typeof this[name] !== 'function') return;
		this.clearDirtyState();
		if (!silent && this.bodyEl) this.bodyEl.innerHTML = zui.skeletonSettingsGridHtml();
		this[name](silent);
	},

	stopGeoipPoll: function() {
		if (this._geoipPollTimer) { clearInterval(this._geoipPollTimer); this._geoipPollTimer = null; }
	},

	switchSection: function(rawSec, silent, forceDiscard) {
		var self = this, sec = normalizeSection(rawSec);
		if (!silent && !forceDiscard && this.section && this.section !== sec && this.hasDirtyChanges()) {
			this.confirmDiscard(
				function() { self.switchSection(sec, false, true); },
				'当前页面有未保存的设置更改，确定放弃并切换标签页吗？',
				'You have unsaved settings on this tab. Discard changes and switch?',
				'放弃并切换',
				'Discard & Switch'
			);
			return;
		}
		if (this._colorPicker) { try { this._colorPicker.close(); } catch (e) {} this._colorPicker = null; }
		var changed = !!(this.section && this.section !== sec);
		if (changed) {
			this.clearDirtyState();
		}
		if (this.section === 'system' && sec !== 'system' && this._updPollTimer) { clearInterval(this._updPollTimer); this._updPollTimer = null; }
		if (sec !== 'feeds') this.stopGeoipPoll();
		if (sec !== 'logs') this.stopLogsPoll();
		this.section = sec;
		if (this.pillsEl) {
			var activeBtn = null;
			this.pillsEl.querySelectorAll('[data-sec-id]').forEach(function(btn) {
				var on = btn.getAttribute('data-sec-id') === sec;
				btn.classList.toggle('is-active', on);
				if (on) activeBtn = btn;
			});
			if (activeBtn && activeBtn.scrollIntoView) {
				activeBtn.scrollIntoView({ block: 'nearest', inline: 'center' });
				if (window.requestAnimationFrame) window.requestAnimationFrame(function() { if (activeBtn.scrollIntoView) activeBtn.scrollIntoView({ block: 'nearest', inline: 'center' }); });
			}
		}
		if (!silent && this.opts.onSectionChange) this.opts.onSectionChange(sec);
		this.renderSection(sec, silent);
		if (!silent && changed) window.scrollTo(0, 0);
		if (this.bodyEl) triggerTransientAnim(this.bodyEl, 'zora-sec-enter', ['zora-sec-enter'], 260);
	}
};

var SKIP_TAB_KEYS = {
	__init__: 1, __name__: 1, __base__: 1, 'super': 1, extend: 1,
	instantiate: 1, singleton: 1, isSubclass: 1, varargs: 1,
	call: 1, apply: 1, bind: 1, constructor: 1, toString: 1,
	rgbToHex: 1, hexToRgb: 1, rgbToHsv: 1, hsvToRgb: 1, hsvToHex: 1, hexToHsv: 1,
	parseGameExprPreview: 1, normGameMode: 1
};

Object.keys(TAB_MODULES).forEach(function(tabKey) {
	var mod = TAB_MODULES[tabKey];
	if (!mod) return;
	for (var cur = mod; cur && cur !== Object.prototype; cur = Object.getPrototypeOf ? Object.getPrototypeOf(cur) : null) {
		Object.keys(cur).forEach(function(k) {
			if (SKIP_TAB_KEYS[k] || Object.prototype.hasOwnProperty.call(Object.prototype, k)) return;
			if (typeof mod[k] === 'function' && !Object.prototype.hasOwnProperty.call(settingsProto, k)) {
				settingsProto[k] = mod[k];
			}
		});
	}
});

var parseGameExprPreview = tabQos.parseGameExprPreview, normGameMode = tabQos.normGameMode;
var hexToRgb = tabAppearance.hexToRgb, rgbToHex = tabAppearance.rgbToHex, rgbToHsv = tabAppearance.rgbToHsv, hsvToRgb = tabAppearance.hsvToRgb, hsvToHex = tabAppearance.hsvToHex, hexToHsv = tabAppearance.hexToHsv;

return baseclass.extend(settingsProto);
