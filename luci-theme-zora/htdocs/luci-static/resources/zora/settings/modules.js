'use strict';
'require baseclass';
'require zora.dom as dom';
'require zora.i18n as zi18n';
'require zora.rpc as zrpc';
'require zora.ui_controls as zui';
'require zora.widgets as zwidgets';
'require zora.settings.shared as S';

var esc = S.esc, safeCall = S.safeCall, fmtTime = S.fmtTime, toast = S.toast, AD_TRASH_SVG = S.AD_TRASH_SVG, L = S.L, zConfirm = S.zConfirm, gEl = S.gEl;
var NATIVE_CONFIG_MODULES = { 'zora.autodirect': 1, 'zora.ap.ssh': 1 };

function asArray(v) { return Array.isArray(v) ? v : []; }
function asObject(v) { return (v && typeof v === 'object' && !Array.isArray(v)) ? v : {}; }
function moduleIdOf(m) { return String((m && (m.id || m.module || m.module_id)) || '').trim(); }
function manifestOf(m) { return asObject((m && (m.manifest || m.manifest_summary || m.meta)) || m); }
function moduleKind(m) {
	var mf = manifestOf(m), k = String((m && (m.kind || m.type)) || mf.kind || '').trim().toLowerCase();
	return k === 'l2' ? 'L2' : (k === 'l1' ? 'L1' : '');
}
function moduleActions(m, key) {
	var mf = manifestOf(m);
	var src = (m && Array.isArray(m[key])) ? m[key] : (Array.isArray(mf[key]) ? mf[key] : []);
	return asArray(src).map(function(x) { return String(x || '').trim(); }).filter(Boolean);
}
function moduleLimits(m) {
	var mf = manifestOf(m);
	return asObject((m && m.limits) || mf.limits || {});
}
function moduleIsUnsigned(m) {
	if (!m) return true;
	if (m.unsigned === true || m.signed === false || m.verified === false) return true;
	return !(m.verified === true || m.signed === true);
}
function moduleEnabledState(m) {
	if (!m) return null;
	if (typeof m.enabled === 'boolean') return m.enabled;
	if (typeof m.active === 'boolean') return m.active;
	var st = String(m.status || m.state || '').trim().toLowerCase();
	if (!st) return null;
	if (st === 'disabled' || st === 'stopped' || st === 'inactive') return false;
	if (st === 'enabled' || st === 'running' || st === 'active' || st === 'ready') return true;
	return null;
}
function responseError(res, fallback) {
	var e = (res && typeof res === 'object') ? (res.error || res.message || res.status || res.state || res.detail) : '';
	e = String(e == null ? '' : e).trim();
	return e || fallback;
}
function normalizeModuleList(res) {
	var fallback = L('模块列表不可用', 'Module list unavailable');
	if (Array.isArray(res)) return { ok: true, modules: res };
	if (!res || typeof res !== 'object') return { ok: false, modules: [], error: fallback };
	if (res.success === false || res.ok === false) return { ok: false, modules: [], error: responseError(res, fallback) };
	var list = Array.isArray(res.modules) ? res.modules : (Array.isArray(res.items) ? res.items : null);
	if (!list) return { ok: false, modules: [], error: responseError(res, fallback) };
	return { ok: true, modules: list };
}
function findModule(ctrl, id) {
	var list = asArray(ctrl && ctrl.modulesData && ctrl.modulesData.modules);
	for (var i = 0; i < list.length; i++) {
		if (moduleIdOf(list[i]) === id) return list[i];
	}
	return null;
}
function renderActionPills(list, emptyText) {
	if (!list.length) return '<span class="zora-muted-note">' + esc(emptyText) + '</span>';
	return list.map(function(a) { return '<span class="badge-pill mono" style="font-size:10.5px;">' + esc(a) + '</span>'; }).join(' ');
}
function buildModuleCard(m, idx) {
	var id = moduleIdOf(m);
	if (!id) return '';
	var mf = manifestOf(m), kind = moduleKind(m);
	var name = String(m.name || m.title || mf.name || mf.title || id);
	var desc = String(m.description || m.desc || mf.description || mf.desc || '');
	var version = String(m.version || mf.version || '');
	var enabled = moduleEnabledState(m);
	var rawStatus = String(m.status || m.state || '').trim();
	var enabledText = enabled === true ? L('已启用', 'Enabled') : (enabled === false ? L('已禁用', 'Disabled') : (rawStatus || L('未知', 'Unknown')));
	var statusText = (rawStatus && enabledText.toLowerCase() !== rawStatus.toLowerCase()) ? (enabledText + ' · ' + rawStatus) : enabledText;
	var enabledCls = enabled === true ? 'is-ok' : (enabled === false ? 'is-warn' : '');
	var unsigned = moduleIsUnsigned(m);
	var readActs = moduleActions(m, 'read_actions');
	var writeActs = moduleActions(m, 'write_actions');
	var limits = moduleLimits(m);
	var limitBits = [];
	if (limits.mem_mb != null) limitBits.push(L('内存 ≤ ' + limits.mem_mb + ' MB', 'Memory ≤ ' + limits.mem_mb + ' MB'));
	if (limits.rpc_timeout_ms != null) limitBits.push('RPC ' + limits.rpc_timeout_ms + ' ms');
	if (limits.job_timeout_ms != null) limitBits.push(L('任务 ' + limits.job_timeout_ms + ' ms', 'Job ' + limits.job_timeout_ms + ' ms'));
	var hasCfg = !!NATIVE_CONFIG_MODULES[id];
	var actionBtns = '';
	if (enabled !== true) actionBtns += '<button type="button" class="btn-tactile is-sm" data-mod-action="enable" data-mod-id="' + esc(id) + '">' + esc(L('启用', 'Enable')) + '</button>';
	if (enabled !== false) actionBtns += '<button type="button" class="btn-tactile is-sm" data-mod-action="disable" data-mod-id="' + esc(id) + '">' + esc(L('禁用', 'Disable')) + '</button>';
	actionBtns += '<button type="button" class="btn-tactile is-sm" data-mod-action="reload" data-mod-id="' + esc(id) + '">' + esc(L('重载', 'Reload')) + '</button>';
	if (hasCfg) actionBtns += '<button type="button" class="btn-tactile is-sm is-primary" data-mod-config="' + esc(id) + '">' + esc(L('配置', 'Configure')) + '</button>';
	var statusDetail = String(m.status_detail || m.error || m.last_error || '');
	return '<article class="bento-card zora-set-card" data-module-card="' + esc(id) + '" style="grid-column:1 / -1;">' +
		'<div class="card-head">' +
			'<div style="min-width:0;flex:1;">' +
				'<div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">' +
					'<h2 class="card-title">' + esc(name) + '</h2>' +
					(kind ? '<span class="badge-pill mono is-accent">' + esc(kind) + '</span>' : '') +
					'<span class="badge-pill ' + enabledCls + '">' + esc(statusText) + '</span>' +
					(unsigned ? '<span class="badge-pill is-warn">' + esc(L('未签名', 'Unsigned')) + '</span>' : '<span class="badge-pill is-ok">' + esc(L('已签名', 'Signed')) + '</span>') +
					(version ? '<span class="badge-pill mono">v' + esc(version) + '</span>' : '') +
				'</div>' +
				'<p class="zora-card-desc mono" style="font-size:11.5px;">' + esc(id) + (desc ? (' · ' + esc(desc)) : '') + '</p>' +
			'</div>' +
			'<div class="zora-btn-row">' + actionBtns + '</div>' +
		'</div>' +
		'<div class="zora-set-stack" style="gap:8px;">' +
			'<div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;font-size:12px;">' +
				'<span class="zora-field-label" style="margin:0;">' + esc(L('读取权限', 'Read')) + '</span>' + renderActionPills(readActs, L('无', 'None')) +
				'<span class="zora-field-label" style="margin:0 0 0 8px;">' + esc(L('写入权限', 'Write')) + '</span>' + renderActionPills(writeActs, L('无', 'None')) +
			'</div>' +
			'<div class="zora-muted-note mono" style="font-size:11.5px;">' + esc(limitBits.length ? limitBits.join(' · ') : L('未声明资源限制', 'No resource limits declared')) + '</div>' +
			(statusDetail ? '<div class="zora-muted-note mono" style="font-size:11.5px;color:var(--danger);">' + esc(statusDetail) + '</div>' : '') +
		'</div>' +
	'</article>';
}

return baseclass.extend({
	renderModules: function(silent) {
		var self = this;
		if (this._destroyed) return Promise.resolve();
		if (!silent && this.bodyEl) this.bodyEl.innerHTML = zui.skeletonSettingsGridHtml();
		if (typeof zrpc.callModuleList !== 'function') {
			this.modulesData = { available: false, modules: [], error: L('模块列表 RPC 不可用', 'Module list RPC unavailable') };
			this.paintModules();
			return Promise.resolve();
		}
		return safeCall(zrpc.callModuleList()).then(function(res) {
			if (self._destroyed || self.section !== 'modules') return;
			var parsed = normalizeModuleList(res);
			if (!parsed.ok) {
				self.modulesData = { available: false, modules: [], error: parsed.error || L('模块列表不可用', 'Module list unavailable') };
				self.paintModules();
				return;
			}
			var mods = parsed.modules;
			var statusJobs = mods.map(function(m) {
				var id = moduleIdOf(m);
				if (!id || typeof zrpc.callModuleStatus !== 'function') return Promise.resolve(null);
				return safeCall(zrpc.callModuleStatus(id)).then(function(st) {
					if (self._destroyed || self.section !== 'modules') return null;
					if (!st || typeof st !== 'object' || st.success === false || st.ok === false) return null;
					return { id: id, status: st };
				});
			});
			return Promise.all(statusJobs).then(function(statuses) {
				if (self._destroyed || self.section !== 'modules') return;
				var byId = {};
				statuses.forEach(function(item) { if (item && item.id) byId[item.id] = item.status; });
				var merged = mods.map(function(m) {
					var id = moduleIdOf(m), st = byId[id] || {};
					var statusObj = asObject(st.status && typeof st.status === 'object' ? st.status : (st.module && typeof st.module === 'object' ? st.module : st));
					var out = Object.assign({}, m);
					Object.keys(statusObj).forEach(function(k) {
						if (k === 'success' || k === 'ok') return;
						if (out[k] == null || k === 'enabled' || k === 'status' || k === 'state') out[k] = statusObj[k];
					});
					if (out.status == null && statusObj.state != null) out.status = statusObj.state;
					return out;
				});
				self.modulesData = { available: true, modules: merged, error: '' };
				self.paintModules();
			});
		});
	},

	paintModules: function() {
		if (this._destroyed || !this.bodyEl) return;
		var d = this.modulesData || { available: false, modules: [], error: '' };
		var bodyHtml = '';
		if (!d.available) {
			bodyHtml = '<article class="bento-card zora-set-card" id="zora-modules-unavailable" style="grid-column:1 / -1;">' +
				'<div class="card-head"><div><h2 class="card-title">' + esc(L('模块', 'Modules')) + '</h2>' +
				'<p class="zora-card-desc">' + esc(L('模块 broker 暂不可用，请检查后端状态或重试。', 'Module broker unavailable. Check backend status or retry.')) + '</p></div>' +
				'<button type="button" class="btn-tactile" data-mod-retry="1">' + esc(L('重试', 'Retry')) + '</button></div>' +
				(d.error ? '<div class="zora-muted-note mono" style="font-size:11.5px;color:var(--danger);">' + esc(d.error) + '</div>' : '') +
				'</article>';
		} else if (!d.modules.length) {
			bodyHtml = '<article class="bento-card zora-set-card" id="zora-modules-empty" style="grid-column:1 / -1;">' +
				'<div class="card-head"><div><h2 class="card-title">' + esc(L('模块', 'Modules')) + '</h2>' +
				'<p class="zora-card-desc">' + esc(L('尚未安装任何 L1 / L2 模块。', 'No L1 / L2 modules are installed yet.')) + '</p></div>' +
				'<button type="button" class="btn-tactile" data-mod-retry="1">' + esc(L('刷新', 'Refresh')) + '</button></div>' +
				'</article>';
		} else {
			bodyHtml = d.modules.map(buildModuleCard).join('');
		}
		var configSlotHtml =
			'<article class="bento-card zora-set-card" id="zora-ad-set-card" style="grid-column:1 / -1;" hidden></article>' +
			'<article class="bento-card zora-set-card" id="zora-ap-set-card" style="grid-column:1 / -1;" hidden></article>';
		this.bodyEl.innerHTML = '<div class="zora-settings-grid">' + bodyHtml + configSlotHtml + '</div>';
		this.bindModulesEvents();
		var pendingCfg = (typeof window !== 'undefined' && window.__zoraPendingModuleConfig) ? String(window.__zoraPendingModuleConfig) : '';
		if (pendingCfg) {
			window.__zoraPendingModuleConfig = null;
			if (pendingCfg === 'zora.autodirect' && d.available && findModule(this, pendingCfg)) {
				this._openAutoDirectConfig();
			} else if (pendingCfg === 'zora.ap.ssh' && d.available && findModule(this, pendingCfg)) {
				this._openApConfig();
			}
		} else if (this._activeModuleConfig === 'zora.autodirect' && d.available && findModule(this, 'zora.autodirect')) {
			this._openAutoDirectConfig();
		} else if (this._activeModuleConfig === 'zora.ap.ssh' && d.available && findModule(this, 'zora.ap.ssh')) {
			this._openApConfig();
		}
	},

	bindModulesEvents: function() {
		var self = this;
		if (!this.bodyEl || this.bodyEl._zoraModulesBound) return;
		this.bodyEl._zoraModulesBound = true;
		this.bodyEl.addEventListener('click', function(ev) {
			if (self.section !== 'modules') return;
			var t = ev.target;
			if (!t || !t.closest) return;
			var retry = t.closest('[data-mod-retry]');
			if (retry) { ev.preventDefault(); self.renderModules(false); return; }
			var cfgBtn = t.closest('[data-mod-config]');
			if (cfgBtn) {
				ev.preventDefault();
				var cfgId = cfgBtn.getAttribute('data-mod-config');
				if (cfgId === 'zora.autodirect') {
					if (self._activeModuleConfig === 'zora.autodirect') self._closeAutoDirectConfig();
					else self._openAutoDirectConfig();
				} else if (cfgId === 'zora.ap.ssh') {
					if (self._activeModuleConfig === 'zora.ap.ssh') self._closeApConfig();
					else self._openApConfig();
				}
				return;
			}
			var adClose = t.closest('#zora-ad-set-close');
			if (adClose) { ev.preventDefault(); self._closeAutoDirectConfig(); return; }
			var apClose = t.closest('#zora-ap-set-close');
			if (apClose) { ev.preventDefault(); self._closeApConfig(); return; }
			var actBtn = t.closest('[data-mod-action]');
			if (actBtn) {
				ev.preventDefault();
				self.handleModuleAction(actBtn.getAttribute('data-mod-action'), actBtn.getAttribute('data-mod-id'));
			}
		});
	},

	handleModuleAction: function(action, id, path) {
		var self = this;
		var mod = findModule(this, String(id || ''));
		if (!mod || !action) return Promise.resolve();
		var run = function() {
			if (typeof zrpc.callModuleManage !== 'function') {
				toast(L('模块管理 RPC 不可用', 'Module manage RPC unavailable'), 'warn');
				return Promise.resolve();
			}
			return Promise.resolve(zrpc.callModuleManage(action, id, path ? String(path) : '')).then(function(res) {
				if (res && res.success === false) throw new Error(res.error || res.message || L('模块操作失败', 'Module action failed'));
				if (self._destroyed) return;
				toast(L('模块 ' + id + ' 已执行 ' + action, 'Module ' + id + ' ' + action + ' completed'), 'ok');
				return self.renderModules(true);
			}).catch(function(err) {
				if (self._destroyed) return;
				toast(L('模块操作失败: ', 'Module action failed: ') + ((err && err.message) || ''), 'danger');
			});
		};
		if (action === 'enable' && moduleIsUnsigned(mod)) {
			return zConfirm(
				L('警告：模块 ' + id + ' 未包含有效 Ed25519 签名。启用未签名模块将允许未经审核的代码在本机运行，请确认来源可信。', 'Warning: module ' + id + ' has no valid Ed25519 signature. Enabling an unsigned module allows unreviewed code to run on this router. Only continue if you trust the source.'),
				{ title: L('启用未签名模块？', 'Enable Unsigned Module?'), confirmText: L('我已了解风险，仍然启用', 'Enable Anyway'), danger: true }
			).then(function(ok) { if (!ok || self._destroyed || self.section !== 'modules') return; return run(); });
		}
		return run();
	},

	_closeApConfig: function() {
		if (this._activeModuleConfig === 'zora.ap.ssh') this._activeModuleConfig = null;
		var card = gEl('zora-ap-set-card');
		if (card) { card.hidden = true; card.innerHTML = ''; }
	},

	_openApConfig: function() {
		var self = this, card = gEl('zora-ap-set-card');
		if (!card) return;
		this._closeAutoDirectConfig();
		this._activeModuleConfig = 'zora.ap.ssh';
		card.hidden = false;
		card.innerHTML = '<div class="zora-empty"><div class="spinning">' + esc(L('正在加载 AP SSH 配置…', 'Loading AP SSH config…')) + '</div></div>';
		var reqSeq = (this._apCfgSeq || 0) + 1;
		this._apCfgSeq = reqSeq;
		if (typeof zrpc.callModuleRead !== 'function') {
			card.innerHTML = '<div class="zora-empty">' + esc(L('模块读取 RPC 不可用', 'module_read RPC unavailable')) + '</div>';
			return Promise.resolve();
		}
		return safeCall(zrpc.callModuleRead('zora.ap.ssh', 'ap_list', '{}')).then(function(res) {
			if (self._destroyed || self.section !== 'modules' || self._apCfgSeq !== reqSeq || self._activeModuleConfig !== 'zora.ap.ssh') return;
			self._apConfigData = (res && res.success !== false && res.data && typeof res.data === 'object') ? res.data : { aps: [], fixture_mode: false, error: responseError(res, '') };
			self._paintApConfigCard(self._apConfigData);
			try { card.scrollIntoView({ behavior: 'smooth', block: 'nearest' }); } catch (e) {}
		});
	},

	_paintApConfigCard: function(dataInput) {
		var self = this, card = gEl('zora-ap-set-card');
		if (!card || this._destroyed || this.section !== 'modules') return;
		var d = dataInput || {};
		var aps = asArray(d.aps);
		var fixture = !!d.fixture_mode;
		var modeBadge = fixture
			? '<span class="badge-pill is-warn">' + esc(L('演示数据', 'Fixture Mode')) + '</span>'
			: '<span class="badge-pill is-ok">' + esc(L('实时 SSH', 'Live SSH')) + '</span>';
		var rowsHtml = aps.length ? aps.map(function(ap) {
			var id = String(ap.id || '');
			var name = String(ap.name || id);
			var host = String(ap.host || '');
			var port = ap.port != null ? String(ap.port) : '22';
			var user = String(ap.user || 'root');
			var driver = String(ap.driver || 'auto');
			return '<div class="zora-compact-row">' +
				'<div class="zora-compact-main">' +
					'<strong style="font-size:13px;">' + esc(name) + '</strong>' +
					'<span class="badge-pill mono">' + esc(id) + '</span>' +
					'<span class="badge-pill mono">' + esc(driver) + '</span>' +
					(ap.key_configured ? ('<span class="badge-pill is-ok">' + esc(L('已配私钥', 'Key Set')) + '</span>') : '') +
					(ap.allow_legacy_ssh_rsa ? '<span class="badge-pill mono">ssh-rsa</span>' : '') +
					'<span class="zora-muted-note mono" style="font-size:11.5px;">' + esc(user + '@' + host + ':' + port) + '</span>' +
				'</div>' +
				'<div class="zora-btn-row">' +
					'<button type="button" class="btn-ghost is-sm" data-ap-edit="' + esc(id) + '">' + esc(L('编辑', 'Edit')) + '</button>' +
					'<button type="button" class="btn-ghost is-sm is-danger-txt" data-ap-del="' + esc(id) + '">' + esc(L('移除', 'Remove')) + '</button>' +
				'</div>' +
			'</div>';
		}).join('') : '<div class="zora-muted-note">' + esc(L('尚未配置 AP，请在下方添加。', 'No AP configured yet. Add one below.')) + '</div>';
		card.innerHTML =
			'<div class="card-head">' +
				'<div style="min-width:0;flex:1;">' +
					'<div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">' +
						'<h2 class="card-title">' + esc(L('无线 AP (SSH)', 'AP SSH')) + '</h2>' +
						modeBadge +
						'<span class="badge-pill mono">' + esc(aps.length + ' AP' + (aps.length === 1 ? '' : 's')) + '</span>' +
					'</div>' +
					'<p class="zora-card-desc">' + esc(L('配置 AP 只读 SSH 采集目标；运行状态请在首页 Bento「无线」卡片查看。', 'Configure read-only SSH targets; view live telemetry in the Overview APs Bento card.')) + '</p>' +
				'</div>' +
				'<div class="zora-btn-row">' +
					'<button type="button" class="btn-ghost is-sm" id="zora-ap-set-close">' + esc(L('收起', 'Close')) + '</button>' +
				'</div>' +
			'</div>' +
			'<div class="zora-set-stack" style="gap:12px;">' +
				(fixture ? '<div class="zora-muted-note">' + esc(L('当前模块以演示模式启动（--fixture-dir），保存实机 AP 后需切换到 SSH 模式生效。', 'Module is running in fixture mode (--fixture-dir); live SSH polling activates once switched off fixtures.')) + '</div>' : '') +
				'<div class="zora-list-stack" id="zora-ap-list">' + rowsHtml + '</div>' +
				'<div class="zora-form-grid-2">' +
					'<label class="zora-field"><span>' + esc(L('AP ID（小写字母/数字/连字符）', 'AP ID')) + '</span><input type="text" class="zora-input mono" id="zora-ap-id" placeholder="living-room"></label>' +
					'<label class="zora-field"><span>' + esc(L('显示名称', 'Display Name')) + '</span><input type="text" class="zora-input" id="zora-ap-name" placeholder="' + esc(L('客厅 BE6500 Pro', 'Living Room AP')) + '"></label>' +
					'<label class="zora-field"><span>' + esc(L('主机地址（IP / 主机名）', 'Host')) + '</span><input type="text" class="zora-input mono" id="zora-ap-host" placeholder="192.168.1.2"></label>' +
					'<label class="zora-field"><span>' + esc(L('SSH 端口', 'SSH Port')) + '</span><input type="number" class="zora-input mono" id="zora-ap-port" min="1" max="65535" value="22"></label>' +
					'<label class="zora-field"><span>' + esc(L('SSH 用户名', 'SSH User')) + '</span><input type="text" class="zora-input mono" id="zora-ap-user" value="root"></label>' +
					'<label class="zora-field"><span>' + esc(L('解析驱动', 'Driver')) + '</span><select class="zora-select" id="zora-ap-driver"><option value="">' + esc(L('自动检测', 'Auto Detect')) + '</option><option value="qca_wlanconfig">qca_wlanconfig (Qualcomm)</option><option value="iw_nl80211">iw_nl80211 (Standard/MTK)</option></select></label>' +
					'<label class="zora-field"><span>' + esc(L('私钥路径（相对 data/，可选）', 'Key File (relative to data/)')) + '</span><input type="text" class="zora-input mono" id="zora-ap-key" placeholder="id_ed25519"></label>' +
					'<label class="zora-field"><span>' + esc(L('允许旧版 ssh-rsa', 'Allow Legacy ssh-rsa')) + '</span><div style="padding-top:6px;"><button type="button" class="zora-switch" id="zora-ap-legacy-rsa" role="switch" aria-checked="false"></button></div></label>' +
				'</div>' +
				'<div class="zora-btn-row">' +
					'<button type="button" class="btn-tactile is-primary" id="zora-ap-save">' + esc(L('保存 AP', 'Save AP')) + '</button>' +
					'<button type="button" class="btn-ghost" id="zora-ap-refresh">' + esc(L('刷新列表', 'Refresh')) + '</button>' +
				'</div>' +
			'</div>';
		var legacySw = gEl('zora-ap-legacy-rsa');
		if (legacySw) legacySw.addEventListener('click', function() {
			legacySw.setAttribute('aria-checked', String(legacySw.getAttribute('aria-checked') !== 'true'));
		});
		var editingApKeySet = false;
		var fillForm = function(ap) {
			var setV = function(id, v) { var el = gEl(id); if (el) el.value = v == null ? '' : String(v); };
			setV('zora-ap-id', ap.id || '');
			setV('zora-ap-name', ap.name || '');
			setV('zora-ap-host', ap.host || '');
			setV('zora-ap-port', ap.port != null ? ap.port : 22);
			setV('zora-ap-user', ap.user || 'root');
			setV('zora-ap-driver', ap.driver || '');
			setV('zora-ap-key', ap.key_file || '');
			editingApKeySet = !!(ap.key_configured && !ap.key_file);
			var keyEl = gEl('zora-ap-key');
			if (keyEl) keyEl.placeholder = editingApKeySet ? L('已配私钥，保存请重填文件名（如 id_rsa）', 'Key set; re-enter filename to keep') : 'id_ed25519';
			if (legacySw) legacySw.setAttribute('aria-checked', String(!!ap.allow_legacy_ssh_rsa));
		};
		card.querySelectorAll('[data-ap-edit]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				var targetId = btn.getAttribute('data-ap-edit');
				for (var i = 0; i < aps.length; i++) if (String(aps[i].id) === targetId) { fillForm(aps[i]); break; }
			});
		});
		card.querySelectorAll('[data-ap-del]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				var targetId = btn.getAttribute('data-ap-del');
				if (!targetId || typeof zrpc.callModuleWrite !== 'function') return;
				zConfirm(
					L('确认移除 AP「' + targetId + '」？', 'Remove AP "' + targetId + '"?'),
					{ title: L('移除 AP', 'Remove AP'), confirmText: L('移除', 'Remove'), danger: true }
				).then(function(ok) {
					if (!ok || self._destroyed || self.section !== 'modules') return;
					return Promise.resolve(zrpc.callModuleWrite('zora.ap.ssh', 'ap_remove', JSON.stringify({ id: targetId }))).then(function(res) {
						if (res && res.success === false) throw new Error(res.error || res.message || L('移除失败', 'Remove failed'));
						toast(L('已移除 AP: ' + targetId, 'Removed AP: ' + targetId), 'ok');
						return self._openApConfig();
					}).catch(function(err) { toast(L('移除失败: ', 'Remove failed: ') + ((err && err.message) || ''), 'danger'); });
				});
			});
		});
		var refBtn = gEl('zora-ap-refresh');
		if (refBtn) refBtn.addEventListener('click', function() { self._openApConfig(); });
		var saveBtn = gEl('zora-ap-save');
		if (saveBtn) saveBtn.addEventListener('click', function() {
			if (typeof zrpc.callModuleWrite !== 'function') { toast(L('模块写入 RPC 不可用', 'module_write RPC unavailable'), 'warn'); return; }
			var val = function(id) { var el = gEl(id); return el ? String(el.value || '').trim() : ''; };
			var id = val('zora-ap-id'), host = val('zora-ap-host'), user = val('zora-ap-user') || 'root';
			var portNum = Number(val('zora-ap-port') || '22');
			if (!id || !host) { toast(L('请填写 AP ID 和主机地址', 'AP ID and host are required'), 'warn'); return; }
			if (!isFinite(portNum) || portNum < 1 || portNum > 65535) { toast(L('SSH 端口需在 1–65535 之间', 'Port must be 1–65535'), 'warn'); return; }
			var payload = {
				id: id,
				name: val('zora-ap-name'),
				host: host,
				port: Math.round(portNum),
				user: user,
				allow_legacy_ssh_rsa: legacySw ? (legacySw.getAttribute('aria-checked') === 'true') : false
			};
			var drv = val('zora-ap-driver'); if (drv) payload.driver = drv;
			var key = val('zora-ap-key'); if (key) payload.key_file = key;
			var doSave = function() {
				saveBtn.disabled = true;
				Promise.resolve(zrpc.callModuleWrite('zora.ap.ssh', 'ap_upsert', JSON.stringify(payload))).then(function(res) {
					if (res && res.success === false) throw new Error(res.error || res.message || L('保存失败', 'Save failed'));
					toast(L('已保存 AP: ' + id, 'Saved AP: ' + id), 'ok');
					return self._openApConfig();
				}).catch(function(err) {
					toast(L('保存 AP 失败: ', 'Failed to save AP: ') + ((err && err.message) || ''), 'danger');
				}).finally(function() { if (saveBtn) saveBtn.disabled = false; });
			};
			if (!key && editingApKeySet) {
				zConfirm(
					L('未填写私钥文件名，继续保存将清除当前已配置的 SSH 私钥。确定继续？', 'Key file is blank. Saving will clear the currently configured SSH key. Continue?'),
					{ title: L('清除已配置私钥？', 'Clear Configured Key?'), confirmText: L('仍然保存', 'Save Anyway'), danger: true }
				).then(function(ok) { if (ok && !self._destroyed && self.section === 'modules') doSave(); });
				return;
			}
			doSave();
		});
	},

	_closeAutoDirectConfig: function() {
		if (this._activeModuleConfig === 'zora.autodirect') this._activeModuleConfig = null;
		var card = gEl('zora-ad-set-card');
		if (card) { card.hidden = true; card.innerHTML = ''; }
		if (typeof this.clearDirtyState === 'function') this.clearDirtyState();
	},

	_openAutoDirectConfig: function() {
		var self = this;
		var card = gEl('zora-ad-set-card');
		if (!card) return;
		this._closeApConfig();
		this._activeModuleConfig = 'zora.autodirect';
		card.hidden = false;
		card.innerHTML = '<div class="zora-empty"><div class="spinning">' + esc(L('正在加载自动直连配置…', 'Loading Auto-Direct config…')) + '</div></div>';
		var reqSeq = (this._adCfgSeq || 0) + 1;
		this._adCfgSeq = reqSeq;
		Promise.all([
			zrpc.callAutoDirectView().catch(function() { return null; }),
			safeCall(zrpc.callCapabilities())
		]).then(function(pair) {
			if (self._destroyed || self.section !== 'modules' || self._adCfgSeq !== reqSeq || self._activeModuleConfig !== 'zora.autodirect') return;
			if (pair[1] && typeof pair[1] === 'object') self.caps = pair[1];
			self._adConfigData = pair[0] || {};
			self._paintAutoDirectConfigCard(self._adConfigData);
			try { card.scrollIntoView({ behavior: 'smooth', block: 'nearest' }); } catch (e) {}
		});
	},

	_paintAutoDirectConfigCard: function(adInput) {
		var self = this, card = gEl('zora-ad-set-card');
		if (!card || this._destroyed || this.section !== 'modules') return;
		var ad = adInput || {};
		var adCfg = (ad && typeof ad.config === 'object' && ad.config) ? ad.config : ad;
		var adAvail = !!ad.available;
		var adWritable = !!(ad.available && ad.writable);
		var adEnabled = (typeof adCfg.enabled === 'boolean') ? adCfg.enabled : !!ad.enabled;
		var adHourRaw = (adCfg.run_hour != null) ? Number(adCfg.run_hour) : ((ad.run_hour != null) ? Number(ad.run_hour) : 2);
		var adHour = (isFinite(adHourRaw) && adHourRaw >= 0 && adHourRaw <= 23) ? Math.floor(adHourRaw) : 2;
		var adMaxNew = (adCfg.max_new != null && isFinite(Number(adCfg.max_new))) ? Number(adCfg.max_new) : 40;
		var adRetest = (adCfg.retest_max != null && isFinite(Number(adCfg.retest_max))) ? Number(adCfg.retest_max) : 10;
		var adRetry = (adCfg.retry_days != null && isFinite(Number(adCfg.retry_days))) ? Number(adCfg.retry_days) : 7;
		var adTls = (adCfg.tls_max != null && isFinite(Number(adCfg.tls_max))) ? Number(adCfg.tls_max) : 5;
		var adTimeout = (adCfg.probe_timeout != null && isFinite(Number(adCfg.probe_timeout))) ? Number(adCfg.probe_timeout) : 12;
		var adExclArr = Array.isArray(adCfg.exclude) ? adCfg.exclude : (Array.isArray(ad.exclude) ? ad.exclude : []);
		var adExclState = [], adExclSeen = {};
		adExclArr.forEach(function(x) {
			var clean = String(x || '').trim().toLowerCase();
			if (clean && !adExclSeen[clean]) { adExclSeen[clean] = true; adExclState.push(clean); }
		});
		var adExclSearch = '';
		var normalizeAdExclDomain = function(raw) {
			var s = String(raw == null ? '' : raw).trim().toLowerCase();
			if (!s) return '';
			s = s.replace(/^[a-z][a-z0-9+.-]*:\/\//, '');
			s = s.replace(/^\/+/, '');
			s = s.split(/[\/?#]/)[0] || '';
			s = s.replace(/:\d+$/, '');
			s = s.replace(/\s+/g, '');
			s = s.replace(/^\*?\.+/, '').replace(/\.+$/, '');
			return s;
		};
		var isValidAdExclDomain = function(s) {
			if (!s || s.length > 128 || s.indexOf('.') < 0 || s.indexOf('..') >= 0) return false;
			if (!/^[a-z0-9](?:[a-z0-9.-]*[a-z0-9])?$/.test(s)) return false;
			return s.charAt(s.length - 1) !== '-';
		};
		var adExclCountText = function() {
			return L('已排除 ' + adExclState.length + ' 条', adExclState.length + ' excluded');
		};
		var adExclTableHtml = function() {
			var q = String(adExclSearch || '').trim().toLowerCase();
			if (!adExclState.length) return '<div class="zora-ad-excl-empty">' + esc(L('暂无排除域名', 'No excluded domains yet')) + '</div>';
			var filtered = adExclState.filter(function(d) { return !q || d.indexOf(q) >= 0; });
			if (!filtered.length) return '<div class="zora-ad-excl-empty">' + esc(L('没有匹配的域名', 'No matching domains')) + '</div>';
			return filtered.map(function(d) {
				var rm = L('移除 ', 'Remove ') + d;
				return '<div class="zora-ad-excl-row" role="listitem">' +
					'<span class="mono zora-ad-excl-dom" title="' + esc(d) + '">' + esc(d) + '</span>' +
					'<button type="button" class="btn-ghost is-xs is-bare is-ico zora-act-ico is-danger-txt" data-ad-excl-remove="' + esc(d) + '" title="' + esc(rm) + '" aria-label="' + esc(rm) + '">' + AD_TRASH_SVG + '</button>' +
				'</div>';
			}).join('');
		};
		var adGroups = Array.isArray(ad.groups) ? ad.groups : [];
		var adSrcGrp = (adCfg.source_group && String(adCfg.source_group).trim()) || 'Final';
		var adTgtGrp = (adCfg.target_group && String(adCfg.target_group).trim()) || 'AutoDirect';
		var adGroupOptsHtml = function(groups, cur) {
			var list = Array.isArray(groups) ? groups : [], curStr = String(cur || '').trim(), seen = {}, opts = [];
			for (var gi = 0; gi < list.length; gi++) {
				var g = String(list[gi] || '').trim();
				if (!g || seen[g]) continue;
				seen[g] = true; opts.push(g);
			}
			if (curStr && !seen[curStr]) opts.unshift(curStr);
			return opts.map(function(g) { return '<option value="' + esc(g) + '"' + (g === curStr ? ' selected' : '') + '>' + esc(g) + '</option>'; }).join('');
		};
		var pickAdStatusFields = function(st) {
			var out = {};
			if (!st || typeof st !== 'object') return out;
			['engine', 'engine_label', 'adapter', 'writable', 'mounted', 'provider_name', 'provider_path', 'provider_format', 'mount_hint', 'reason', 'singbox_version', 'script_installed', 'jq_installed'].forEach(function(k) {
				if (st[k] !== undefined) out[k] = st[k];
			});
			return out;
		};
		var computeAdStatus = function(src) {
			var cur = (src && typeof src === 'object') ? src : {};
			var avail = cur.available !== undefined ? !!cur.available : !!(cur.writable || (cur.engine && cur.engine !== 'none') || adAvail);
			var writable = !!(avail && cur.writable);
			var baseCaps = (typeof self.getCaps === 'function') ? self.getCaps() : (self.caps || {});
			var baseDeps = (baseCaps.deps && typeof baseCaps.deps === 'object') ? baseCaps.deps : {};
			var baseDep = (baseDeps.autodirect && typeof baseDeps.autodirect === 'object') ? baseDeps.autodirect : {};
			var mergedDep = Object.assign({}, baseDep, {
				status: writable ? 'running' : (avail ? 'readonly' : (baseDep.status || 'missing')),
				writable: writable,
				mounted: typeof cur.mounted === 'boolean' ? cur.mounted : baseDep.mounted,
				adapter: cur.adapter != null ? cur.adapter : (baseDep.adapter || ''),
				provider_name: cur.provider_name != null ? cur.provider_name : (baseDep.provider_name || ''),
				provider_path: cur.provider_path != null ? cur.provider_path : (baseDep.provider_path || ''),
				mount_hint: cur.mount_hint != null ? cur.mount_hint : (baseDep.mount_hint || ''),
				reason: cur.reason != null ? cur.reason : (baseDep.reason || baseCaps.autodirect_reason || ''),
				singbox_version: cur.singbox_version != null ? cur.singbox_version : (baseDep.singbox_version || ''),
				proxy_engine: cur.engine || baseDep.proxy_engine || baseCaps.proxy_engine || '',
				engine_label: cur.engine_label || baseDep.engine_label || baseCaps.proxy_label || ''
			});
			mergedDep.engine = mergedDep.engine_label || mergedDep.proxy_engine || baseDep.engine || '';
			var engLabel = (zwidgets && typeof zwidgets.normalizeProxyEngineLabel === 'function')
				? zwidgets.normalizeProxyEngineLabel(mergedDep.engine_label || mergedDep.engine, mergedDep.proxy_engine)
				: (mergedDep.engine_label || mergedDep.proxy_engine || 'Proxy');
			var effCaps = Object.assign({}, baseCaps, {
				autodirect: writable,
				proxy_active: avail || !!baseCaps.proxy_active,
				proxy_engine: mergedDep.proxy_engine || (avail ? '' : 'none'),
				proxy_label: mergedDep.engine_label || baseCaps.proxy_label || '',
				autodirect_reason: mergedDep.reason || '',
				deps: Object.assign({}, baseDeps, { autodirect: mergedDep })
			});
			var depSt = (zwidgets && typeof zwidgets.getDepStatus === 'function')
				? zwidgets.getDepStatus('autodirect', effCaps)
				: { status: writable ? 'running' : (avail ? 'readonly' : 'missing'), info: mergedDep };
			var modeCls = writable ? 'is-ok' : (avail ? 'is-warn' : '');
			var modeTxt = !avail
				? L('未安装', 'Not Installed')
				: ((zwidgets && typeof zwidgets.resolveAutoDirectModeText === 'function')
					? zwidgets.resolveAutoDirectModeText(mergedDep, engLabel)
					: (writable ? zi18n.t('dep.autodirect.mode_writable', { engine: engLabel }) : zi18n.t('dep.autodirect.mode_readonly', { engine: engLabel })));
			var depHtml = (!writable && depSt.status !== 'running' && zwidgets && typeof zwidgets.renderDepGuideHtml === 'function')
				? zwidgets.renderDepGuideHtml('autodirect', effCaps)
				: '';
			var adapter = String(mergedDep.adapter || ''), adapterTxt = '';
			if (adapter === 'mihomo_rule_provider' || adapter === 'singbox_rule_set') {
				var adapterLabel = adapter === 'mihomo_rule_provider' ? 'mihomo rule-provider' : 'sing-box rule_set';
				var provName = String(mergedDep.provider_name || '').trim(), provPath = String(mergedDep.provider_path || '').trim();
				var adapterBits = [adapterLabel];
				if (provName) adapterBits.push(provName);
				if (provPath) adapterBits.push(provPath);
				adapterTxt = L('规则适配器', 'Adapter') + ': ' + adapterBits.join(' · ');
			}
			return { avail: avail, writable: writable, engLabel: engLabel, mergedDep: mergedDep, effCaps: effCaps, modeCls: modeCls, modeTxt: modeTxt, depHtml: depHtml, adapterTxt: adapterTxt };
		};
		var adStatusInit = computeAdStatus(ad);
		var adHourOpts = '';
		for (var ah = 0; ah < 24; ah++) {
			var ahLabel = (ah < 10 ? '0' : '') + ah + ':00';
			adHourOpts += '<option value="' + ah + '"' + (ah === adHour ? ' selected' : '') + '>' + ahLabel + '</option>';
		}
		var adLastRun = (ad && ad.last_run && typeof ad.last_run === 'object') ? ad.last_run : {};
		var buildAdFailInner = function(lr) {
			if (!lr || lr.status !== 'failed') return '';
			var consec = Number(lr.consecutive_failures || 0), errTxt = String(lr.error || '');
			var head = L('检测失败', 'Check failed') + (consec > 1 ? L('（连续 ' + consec + ' 次）', ' (' + consec + ' runs in a row)') : '');
			return '<strong>' + esc(head) + '</strong>' + (errTxt ? ' <span class="mono">' + esc(errTxt) + '</span>' : '');
		};
		var adFailing = adLastRun.status === 'failed';
		var adFailHtml = '<div class="zora-ad-fail-banner" id="zora-ad-set-fail" role="alert"' + (adFailing ? '' : ' hidden') + '>' + (adFailing ? buildAdFailInner(adLastRun) : '') + '</div>';
		var adHasLastRun = !!(adLastRun.updated || adLastRun.members_count != null || adLastRun.rejected_count != null);
		var adLastRunHtml = adHasLastRun
			? ('<div class="zora-muted-note mono zora-ad-set-summary" id="zora-ad-set-summary">' +
				esc(L('上次检查', 'Checked')) + ': ' + (adLastRun.updated ? esc(fmtTime(adLastRun.updated)) : esc(L('暂无记录', 'Never'))) +
				' · ' + esc(L('已直连 ' + (Number(adLastRun.members_count) || 0) + ' 条', (Number(adLastRun.members_count) || 0) + ' direct')) +
				' · ' + esc(L('已排除 ' + (Number(adLastRun.rejected_count) || 0) + ' 条', (Number(adLastRun.rejected_count) || 0) + ' rejected')) + '</div>')
			: '<div class="zora-muted-note mono zora-ad-set-summary" id="zora-ad-set-summary" hidden></div>';
		var adDepHtml = '<div id="zora-ad-set-dep-wrap"' + (adStatusInit.depHtml ? '' : ' hidden') + '>' + adStatusInit.depHtml + '</div>';
		var adAdapterHtml = '<div class="zora-muted-note mono zora-ad-set-summary" id="zora-ad-set-adapter"' + (adStatusInit.adapterTxt ? '' : ' hidden') + '>' + esc(adStatusInit.adapterTxt) + '</div>';
		var adDisAttr = adAvail ? '' : ' disabled';

		card.innerHTML =
			'<div class="card-head">' +
				'<div style="min-width:0;flex:1;">' +
					'<div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">' +
						'<h2 class="card-title">' + esc(L('自动直连', 'Auto-Direct')) + '</h2>' +
						'<span class="badge-pill ' + adStatusInit.modeCls + '" id="zora-ad-set-badge">' + esc(adStatusInit.modeTxt) + '</span>' +
					'</div>' +
					'<p class="zora-card-desc">' + esc(L('自动检测掉入兜底代理的域名，可直连的切到直连', 'Patrols fallback-proxied domains and routes reachable ones direct')) + '</p>' +
				'</div>' +
				'<div class="zora-btn-row">' +
					'<button type="button" class="zora-switch" id="zora-ad-set-en" role="switch" aria-checked="' + String(adEnabled) + '"' + adDisAttr + '></button>' +
					'<button type="button" class="btn-ghost is-sm" id="zora-ad-set-close">' + esc(L('收起', 'Close')) + '</button>' +
				'</div>' +
			'</div>' +
			'<div class="zora-set-stack">' +
				adDepHtml + adAdapterHtml + adFailHtml +
				'<div class="zora-form-grid-2 zora-ad-set-grid">' +
					'<label class="zora-field"><span>' + esc(L('来源分组 (兜底代理)', 'Source Group (Fallback Proxy)')) + '</span><select class="zora-select" id="zora-ad-set-src"' + adDisAttr + '>' + adGroupOptsHtml(adGroups, adSrcGrp) + '</select></label>' +
					'<label class="zora-field"><span>' + esc(L('目标分组 (自动直连)', 'Target Group (Auto-Direct)')) + '</span><select class="zora-select" id="zora-ad-set-tgt"' + adDisAttr + '>' + adGroupOptsHtml(adGroups, adTgtGrp) + '</select></label>' +
					'<label class="zora-field"><span>' + esc(L('每日检查时间', 'Daily Check Hour')) + '</span><select class="zora-select tabular" id="zora-ad-set-hour"' + adDisAttr + '>' + adHourOpts + '</select></label>' +
					'<label class="zora-field"><span>' + esc(L('单次新探上限 (1–200)', 'Max New Probes (1–200)')) + '</span>' + zui.buildStepperHtml({ id: 'zora-ad-set-maxnew', min: 1, max: 200, step: 1, value: adMaxNew }) + '</label>' +
					'<label class="zora-field"><span>' + esc(L('疑似复测上限 (0–100)', 'Max Retests (0–100)')) + '</span>' + zui.buildStepperHtml({ id: 'zora-ad-set-retest', min: 0, max: 100, step: 1, value: adRetest }) + '</label>' +
					'<label class="zora-field"><span>' + esc(L('失败冷却 (天, 1–90)', 'Failure Cooldown (1–90d)')) + '</span>' + zui.buildStepperHtml({ id: 'zora-ad-set-retry', min: 1, max: 90, step: 1, value: adRetry }) + '</label>' +
					'<label class="zora-field"><span>' + esc(L('TLS 耗时阈值 (秒, 0.5–30)', 'TLS Threshold (0.5–30s)')) + '</span>' + zui.buildStepperHtml({ id: 'zora-ad-set-tls', min: 0.5, max: 30, step: 0.5, value: adTls }) + '</label>' +
					'<label class="zora-field"><span>' + esc(L('单次超时 (秒, 3–60)', 'Probe Timeout (3–60s)')) + '</span>' + zui.buildStepperHtml({ id: 'zora-ad-set-timeout', min: 3, max: 60, step: 1, value: adTimeout }) + '</label>' +
				'</div>' +
				'<div class="zora-ad-excl" id="zora-ad-excl-wrap">' +
					'<div class="zora-ad-excl-head">' +
						'<div class="zora-ad-excl-title"><span class="zora-field-label">' + esc(L('排除域名', 'Excluded Domains')) + '</span><span class="badge-pill is-xs" id="zora-ad-excl-count">' + esc(adExclCountText()) + '</span></div>' +
						'<input type="search" class="zora-input zora-ad-excl-search" id="zora-ad-excl-search" placeholder="' + esc(L('搜索排除域名…', 'Search excluded domains…')) + '" aria-label="' + esc(L('搜索排除域名…', 'Search excluded domains…')) + '">' +
					'</div>' +
					'<div class="zora-ad-excl-add">' +
						'<input type="text" class="zora-input mono" id="zora-ad-excl-input" placeholder="example.com" aria-label="' + esc(L('要排除的域名', 'Domain to exclude')) + '"' + adDisAttr + '>' +
						'<button type="button" class="btn-tactile is-primary is-sm" id="zora-ad-excl-add-btn"' + adDisAttr + '>' + esc(L('添加', 'Add')) + '</button>' +
					'</div>' +
					'<div class="zora-ad-excl-list" id="zora-ad-excl-list" role="list">' + adExclTableHtml() + '</div>' +
					'<span class="zora-field-hint">' + esc(L('这些域名及其子域永远跳过自动直连探测', 'These domains and subdomains always skip auto-direct probing')) + '</span>' +
				'</div>' +
				'<div class="zora-btn-row">' +
					'<button type="button" class="btn-tactile is-primary" id="zora-ad-set-save"' + adDisAttr + '>' + esc(L('保存配置', 'Save Config')) + '</button>' +
					'<button type="button" class="btn-ghost" id="zora-ad-set-dry"' + (adWritable ? '' : ' disabled') + ' title="' + esc(L('仅预览检测结果，不修改规则', 'Preview results only; no rule changes')) + '">' + esc(L('模拟检测', 'Preview')) + '</button>' +
					'<button type="button" class="btn-ghost" id="zora-ad-set-run"' + (adWritable ? '' : ' disabled') + '>' + esc(L('立即检查', 'Run Check')) + '</button>' +
					'<button type="button" class="btn-ghost" id="zora-ad-set-status" title="' + esc(L('重新检测代理内核与规则适配器挂载状态', 'Re-check proxy engine and rule adapter mount status')) + '">' + esc(L('刷新状态', 'Check Status')) + '</button>' +
				'</div>' +
				adLastRunHtml +
			'</div>';

		zui.bindSteppers(card);
		if (zwidgets && typeof zwidgets.bindDepGuideActions === 'function') zwidgets.bindDepGuideActions(card);
		if (!adAvail) {
			card.querySelectorAll('.zora-ad-set-grid input, .zora-ad-set-grid select, .zora-ad-set-grid button').forEach(function(el) { el.disabled = true; });
		}
		var adExclListEl = gEl('zora-ad-excl-list'), adExclCountEl = gEl('zora-ad-excl-count'), adExclSearchEl = gEl('zora-ad-excl-search'), adExclInputEl = gEl('zora-ad-excl-input'), adExclAddBtn = gEl('zora-ad-excl-add-btn');
		var renderAdExclTable = function() {
			if (adExclListEl) adExclListEl.innerHTML = adExclTableHtml();
			if (adExclCountEl) adExclCountEl.textContent = adExclCountText();
		};
		var markAdExclDirty = function() {
			var sb = gEl('zora-ad-set-save');
			if (sb) { sb.classList.add('is-dirty'); self.updateDirtyBar(); }
		};
		var addAdExclDomain = function(raw) {
			var clean = normalizeAdExclDomain(raw);
			if (!clean) { toast(L('请输入要排除的域名', 'Enter a domain to exclude'), 'warn'); return false; }
			if (!isValidAdExclDomain(clean)) { toast(L('域名格式无效（需包含点号，仅允许字母、数字、连字符）', 'Invalid domain (must contain a dot; letters, digits, hyphens only)'), 'warn'); return false; }
			if (adExclState.indexOf(clean) >= 0) { toast(L('该域名已在排除列表中: ' + clean, 'Domain already excluded: ' + clean), 'warn'); return false; }
			adExclState.push(clean);
			markAdExclDirty(); renderAdExclTable();
			if (adExclInputEl) { adExclInputEl.value = ''; try { adExclInputEl.focus(); } catch (err) {} }
			toast(L('已添加排除域名: ' + clean, 'Excluded domain added: ' + clean), 'ok');
			return true;
		};
		if (adExclAddBtn) adExclAddBtn.addEventListener('click', function() { addAdExclDomain(adExclInputEl ? adExclInputEl.value : ''); });
		if (adExclInputEl) adExclInputEl.addEventListener('keydown', function(ev) { if (ev.key === 'Enter') { ev.preventDefault(); addAdExclDomain(adExclInputEl.value); } });
		if (adExclSearchEl) adExclSearchEl.addEventListener('input', function() { adExclSearch = String(adExclSearchEl.value || '').trim().toLowerCase(); renderAdExclTable(); });
		if (adExclListEl) adExclListEl.addEventListener('click', function(ev) {
			var btn = ev.target && ev.target.closest ? ev.target.closest('[data-ad-excl-remove]') : null;
			if (!btn) return;
			var domName = btn.getAttribute('data-ad-excl-remove') || '', idx = adExclState.indexOf(domName);
			if (idx < 0) return;
			adExclState.splice(idx, 1); markAdExclDirty(); renderAdExclTable();
			toast(L('已移除排除域名: ' + domName, 'Excluded domain removed: ' + domName), 'ok');
		});
		var adSw = gEl('zora-ad-set-en');
		var syncAutoDirectUi = function(nextAd) {
			if (!nextAd || typeof nextAd !== 'object') return;
			self._adConfigData = nextAd;
			if (self.ov && self.ov.zwidgets && self.ov.zwidgets.data) self.ov.zwidgets.data.autodirect = nextAd;
			var c = (nextAd.config && typeof nextAd.config === 'object') ? nextAd.config : nextAd;
			var enVal = (typeof c.enabled === 'boolean') ? c.enabled : !!nextAd.enabled;
			if (adSw) adSw.setAttribute('aria-checked', String(enVal));
			var setVal = function(id, v) { var el = gEl(id); if (el && v != null) el.value = String(v); };
			var nextGroups = Array.isArray(nextAd.groups) ? nextAd.groups : adGroups;
			if (Array.isArray(nextAd.groups)) adGroups = nextAd.groups;
			var srcEl = gEl('zora-ad-set-src'), tgtEl = gEl('zora-ad-set-tgt');
			var nextSrc = (c.source_group != null && String(c.source_group).trim()) ? String(c.source_group).trim() : (srcEl && srcEl.value ? srcEl.value : adSrcGrp);
			var nextTgt = (c.target_group != null && String(c.target_group).trim()) ? String(c.target_group).trim() : (tgtEl && tgtEl.value ? tgtEl.value : adTgtGrp);
			if (srcEl) { srcEl.innerHTML = adGroupOptsHtml(nextGroups, nextSrc); srcEl.value = nextSrc; }
			if (tgtEl) { tgtEl.innerHTML = adGroupOptsHtml(nextGroups, nextTgt); tgtEl.value = nextTgt; }
			if (c.run_hour != null) setVal('zora-ad-set-hour', Math.floor(Number(c.run_hour)));
			else if (nextAd.run_hour != null) setVal('zora-ad-set-hour', Math.floor(Number(nextAd.run_hour)));
			if (c.max_new != null) setVal('zora-ad-set-maxnew', c.max_new);
			if (c.retest_max != null) setVal('zora-ad-set-retest', c.retest_max);
			if (c.retry_days != null) setVal('zora-ad-set-retry', c.retry_days);
			if (c.tls_max != null) setVal('zora-ad-set-tls', c.tls_max);
			if (c.probe_timeout != null) setVal('zora-ad-set-timeout', c.probe_timeout);
			var exList = Array.isArray(c.exclude) ? c.exclude : (Array.isArray(nextAd.exclude) ? nextAd.exclude : null);
			if (exList) {
				adExclState.length = 0; var exSeen = {};
				exList.forEach(function(x) { var clean = String(x || '').trim().toLowerCase(); if (clean && !exSeen[clean]) { exSeen[clean] = true; adExclState.push(clean); } });
				renderAdExclTable();
			}
			var lr = (nextAd.last_run && typeof nextAd.last_run === 'object') ? nextAd.last_run : {};
			var failEl = gEl('zora-ad-set-fail');
			if (failEl) { if (lr.status === 'failed') { failEl.hidden = false; failEl.innerHTML = buildAdFailInner(lr); } else { failEl.hidden = true; failEl.innerHTML = ''; } }
			var sumEl = gEl('zora-ad-set-summary');
			if (sumEl && (lr.updated || lr.members_count != null || lr.rejected_count != null)) {
				sumEl.hidden = false;
				sumEl.textContent = L('上次检查', 'Checked') + ': ' + (lr.updated ? fmtTime(lr.updated) : L('暂无记录', 'Never')) +
					' · ' + L('已直连 ' + (Number(lr.members_count) || 0) + ' 条', (Number(lr.members_count) || 0) + ' direct') +
					' · ' + L('已排除 ' + (Number(lr.rejected_count) || 0) + ' 条', (Number(lr.rejected_count) || 0) + ' rejected');
			}
		};
		var applyAutoDirectStatusUi = function(st) {
			if (!st || typeof st !== 'object') return null;
			var fields = pickAdStatusFields(st);
			var baseAd = (self._adConfigData && typeof self._adConfigData === 'object') ? self._adConfigData : ad;
			var merged = Object.assign({}, baseAd, fields);
			if (st.available !== undefined) merged.available = !!st.available;
			else merged.available = !!(fields.writable || (fields.engine && fields.engine !== 'none') || baseAd.available);
			self._adConfigData = merged;
			if (self.ov && self.ov.zwidgets && self.ov.zwidgets.data) self.ov.zwidgets.data.autodirect = Object.assign({}, self.ov.zwidgets.data.autodirect || {}, merged);
			var info = computeAdStatus(merged);
			adAvail = info.avail; adWritable = info.writable;
			var badgeEl = gEl('zora-ad-set-badge');
			if (badgeEl) { badgeEl.className = 'badge-pill' + (info.modeCls ? (' ' + info.modeCls) : ''); badgeEl.textContent = info.modeTxt; }
			var depWrap = gEl('zora-ad-set-dep-wrap');
			if (depWrap) { depWrap.innerHTML = info.depHtml; depWrap.hidden = !info.depHtml; if (info.depHtml && zwidgets && typeof zwidgets.bindDepGuideActions === 'function') zwidgets.bindDepGuideActions(depWrap); }
			var adapterEl = gEl('zora-ad-set-adapter');
			if (adapterEl) { adapterEl.textContent = info.adapterTxt; adapterEl.hidden = !info.adapterTxt; }
			if (adSw) adSw.disabled = !info.avail;
			var saveEl = gEl('zora-ad-set-save'); if (saveEl) saveEl.disabled = !info.avail;
			var dryEl = gEl('zora-ad-set-dry'); if (dryEl) dryEl.disabled = !info.writable;
			var runEl = gEl('zora-ad-set-run'); if (runEl) runEl.disabled = !info.writable;
			if (self.ov && self.ov.zwidgets && typeof self.ov.zwidgets.updateAutoDirect === 'function') self.ov.zwidgets.updateAutoDirect();
			return info;
		};
		if (adSw) {
			var adSwBusy = false;
			adSw.addEventListener('click', function() {
				if (adSwBusy || !adAvail || adSw.disabled) return;
				var prev = adSw.getAttribute('aria-checked') === 'true', next = !prev;
				adSwBusy = true; adSw.setAttribute('aria-checked', String(next));
				zrpc.callAutoDirectAct('set_enabled', next ? '1' : '0').then(function() {
					if (self._adConfigData) { self._adConfigData.enabled = next; if (self._adConfigData.config) self._adConfigData.config.enabled = next; }
					if (self.ov && self.ov.zwidgets && self.ov.zwidgets.data && self.ov.zwidgets.data.autodirect) self.ov.zwidgets.data.autodirect.enabled = next;
					toast(next ? L('已开启每日自动直连检查', 'Auto-Direct daily check enabled') : L('已关闭每日自动直连检查', 'Auto-Direct daily check disabled'), 'ok');
				}).catch(function(e) { adSw.setAttribute('aria-checked', String(prev)); toast(e.message || L('切换失败', 'Toggle failed'), 'danger'); }).finally(function() { adSwBusy = false; });
			});
		}
		var adSaveBtn = gEl('zora-ad-set-save');
		if (adSaveBtn) {
			adSaveBtn.addEventListener('click', function() {
				if (!adAvail || adSaveBtn.disabled) return;
				var adSpecs = [
					{ id: 'zora-ad-set-hour', key: 'run_hour', min: 0, max: 23, intOnly: true, label: L('每日检查时间', 'Daily Check Hour') },
					{ id: 'zora-ad-set-maxnew', key: 'max_new', min: 1, max: 200, intOnly: true, label: L('单次新探上限', 'Max New Probes') },
					{ id: 'zora-ad-set-retest', key: 'retest_max', min: 0, max: 100, intOnly: true, label: L('疑似复测上限', 'Max Retests') },
					{ id: 'zora-ad-set-retry', key: 'retry_days', min: 1, max: 90, intOnly: true, label: L('失败冷却 (天)', 'Failure Cooldown') },
					{ id: 'zora-ad-set-tls', key: 'tls_max', min: 0.5, max: 30, intOnly: false, label: L('TLS 耗时阈值', 'TLS Threshold') },
					{ id: 'zora-ad-set-timeout', key: 'probe_timeout', min: 3, max: 60, intOnly: true, label: L('单次超时 (秒)', 'Probe Timeout') }
				];
				var srcEl = gEl('zora-ad-set-src'), tgtEl = gEl('zora-ad-set-tgt');
				var srcGrp = srcEl ? String(srcEl.value || '').trim() : adSrcGrp, tgtGrp = tgtEl ? String(tgtEl.value || '').trim() : adTgtGrp;
				if (!srcGrp || srcGrp.length > 64 || /\s/.test(srcGrp)) { toast(L('来源分组名称无效', 'Invalid source group'), 'warn'); if (srcEl) try { srcEl.focus(); } catch (err) {} return; }
				if (!tgtGrp || tgtGrp.length > 64 || /\s/.test(tgtGrp)) { toast(L('目标分组名称无效', 'Invalid target group'), 'warn'); if (tgtEl) try { tgtEl.focus(); } catch (err) {} return; }
				var payload = { enabled: adSw ? (adSw.getAttribute('aria-checked') === 'true') : adEnabled, source_group: srcGrp, target_group: tgtGrp };
				for (var ai = 0; ai < adSpecs.length; ai++) {
					var sp = adSpecs[ai], el = gEl(sp.id), raw = el ? String(el.value || '').trim() : '', num = raw !== '' ? Number(raw) : NaN;
					if (!isFinite(num) || num < sp.min || num > sp.max) { toast(L(sp.label + ' 需在 ' + sp.min + '–' + sp.max + ' 范围内', sp.label + ' must be between ' + sp.min + ' and ' + sp.max), 'warn'); if (el) try { el.focus(); } catch (err) {} return; }
					payload[sp.key] = sp.intOnly ? Math.round(num) : (Math.round(num * 10) / 10);
				}
				payload.exclude = adExclState.slice();
				adSaveBtn.disabled = true;
				zrpc.callAutoDirectAct('set_config', JSON.stringify(payload)).then(function() {
					adSaveBtn.classList.remove('is-dirty'); if (typeof self.updateDirtyBar === 'function') self.updateDirtyBar();
					toast(L('自动直连配置已保存', 'Auto-Direct settings saved'), 'ok');
					return Promise.all([zrpc.callAutoDirectView().catch(function() { return null; }), zrpc.callAutoDirectStatus().catch(function() { return null; })]);
				}).then(function(pair) {
					var nextAd = pair && pair[0], nextSt = pair && pair[1];
					if (nextAd && nextAd.success !== false) {
						if (nextSt && nextSt.success !== false) nextAd = Object.assign({}, nextAd, pickAdStatusFields(nextSt));
						syncAutoDirectUi(nextAd); applyAutoDirectStatusUi(nextAd);
					} else if (self._adConfigData) {
						self._adConfigData.enabled = payload.enabled; self._adConfigData.run_hour = payload.run_hour; self._adConfigData.config = payload;
						if (nextSt && nextSt.success !== false) Object.assign(self._adConfigData, pickAdStatusFields(nextSt));
						syncAutoDirectUi(self._adConfigData); applyAutoDirectStatusUi(self._adConfigData);
					} else if (nextSt && nextSt.success !== false) {
						applyAutoDirectStatusUi(nextSt);
					}
				}).catch(function(e) { toast(e.message || L('保存自动直连配置失败', 'Failed to save Auto-Direct settings'), 'danger'); }).finally(function() { adSaveBtn.disabled = !adAvail; });
			});
		}
		var adDryBtn = gEl('zora-ad-set-dry');
		if (adDryBtn) adDryBtn.addEventListener('click', function() { adDryBtn.disabled = true; zrpc.callAutoDirectAct('dry_run', '').then(function() { toast(L('已开始模拟检测，可在首页「自动直连」卡片查看结果', 'Preview started; check results in the Auto-Direct card on Overview'), 'ok'); }).catch(function(e) { toast(e.message || L('模拟检测失败', 'Preview failed'), 'danger'); }).finally(function() { adDryBtn.disabled = false; }); });
		var adRunBtn = gEl('zora-ad-set-run');
		if (adRunBtn) adRunBtn.addEventListener('click', function() { adRunBtn.disabled = true; zrpc.callAutoDirectAct('run', '').then(function() { toast(L('已开始自动直连检查（后台运行）', 'Auto-Direct check started in background'), 'ok'); }).catch(function(e) { toast(e.message || L('启动检查失败', 'Failed to start check'), 'danger'); }).finally(function() { adRunBtn.disabled = !adWritable; }); });
		var adStatusBtn = gEl('zora-ad-set-status');
		if (adStatusBtn) adStatusBtn.addEventListener('click', function() { adStatusBtn.disabled = true; zrpc.callAutoDirectStatus().then(function(st) { var info = applyAutoDirectStatusUi(st); toast(info ? info.modeTxt : L('已刷新规则适配器状态', 'Adapter status refreshed'), info && info.writable ? 'ok' : 'info'); }).catch(function(e) { toast(e.message || L('刷新状态失败', 'Failed to refresh status'), 'danger'); }).finally(function() { adStatusBtn.disabled = false; }); });
	},

	stopModulesViewer: function() {
		this._closeAutoDirectConfig();
		this._closeApConfig();
	}
});
