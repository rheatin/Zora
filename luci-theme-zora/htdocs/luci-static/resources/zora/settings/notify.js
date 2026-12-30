'use strict';
'require baseclass';
'require zora.dom as dom';
'require zora.i18n as zi18n';
'require zora.rpc as zrpc';
'require zora.ui_controls as zui';
'require zora.widgets as zwidgets';
'require zora.settings.shared as S';

var esc = S.esc, safeCall = S.safeCall, fmtTime = S.fmtTime, toast = S.toast, TOGGLE_CHECK_SVG = S.TOGGLE_CHECK_SVG, AD_TRASH_SVG = S.AD_TRASH_SVG, L = S.L, setCollapseOpen = S.setCollapseOpen;

function getNotifyEventLabels() {
	return {
		auto_block: L('自动封禁攻击源', 'Auto-Block Attacker'), new_device: L('新设备接入提示', 'New Device Joined'),
		expire: L('封禁到期解除', 'Block Expired'), final_fallback: L('节点组兜底回落', 'Final Fallback'),
		dep_down: L('依赖服务离线', 'Service Down'), dep_up: L('依赖服务恢复', 'Service Recovered'),
		daily_report: L('每日流量日报', 'Daily Traffic Report'), sys_alert: L('内存 / OOM / CT 告警', 'Memory / OOM / CT Alert'),
		qos_alert: L('QoSmate 丢包异常', 'QoSmate Drop Alert'),
		autodirect_change: L('自动直连变动/异常', 'Auto-Direct Changes / Errors'),
		autodirect_patrol: L('自动直连检查摘要', 'Auto-Direct Check Summary')
	};
}

function cleanChannelName(raw) { return String(zrpc.stripEmoji(raw) || '').trim().replace(/[\s,:;，。：；\-–—·\/]+$/, ''); }

return baseclass.extend({
	/* ======================================================================
	   SECTION 6: NOTIFICATIONS, DAILY DIGEST, AUTO-DIRECT & ALERT THRESHOLDS
	   ====================================================================== */
	renderNotify: function(silent) {
		var self = this;
		if (!silent) this.bodyEl.innerHTML = zui.skeletonSettingsGridHtml();
		Promise.all([
			safeCall(zrpc.callNotifyGet()),
			safeCall(zrpc.callAlertCfgGet()),
			zrpc.callAutoDirectView().catch(function() { return null; }),
			safeCall(zrpc.callCapabilities())
		]).then(function(res) {
			if (self.section !== 'notify') return;
			if (res[3] && typeof res[3] === 'object') self.caps = res[3];
			self.notifyData = {
				notify: res[0] || {},
				alertCfg: (res[1] && res[1].config) || {},
				lastReportDay: (res[1] && res[1].last_report_day) || '',
				autodirect: res[2] || null
			};
			self.paintPreservingScroll(silent, function() { self.paintNotify(); });
		});
	},

	bindNotifyEvents: function() {
		zui.bindSteppers(this.bodyEl);
	},

	paintNotify: function() {
		var self = this;
		var s = this.notifyData || {};
		var n = s.notify || {};
		var channels = n.channels || [];
		var evNames = n.event_names || ['auto_block', 'new_device', 'expire', 'final_fallback', 'dep_down', 'dep_up', 'daily_report', 'sys_alert', 'qos_alert', 'autodirect_change', 'autodirect_patrol'];
		var evMap = n.events || {};
		var ac = s.alertCfg || {};
		var lastReportDay = s.lastReportDay || '';
		var notifyEventLabels = getNotifyEventLabels();
		var ad = s.autodirect || {};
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
		var adExclState = [];
		var adExclSeen = {};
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
			if (!adExclState.length) {
				return '<div class="zora-ad-excl-empty">' + esc(L('暂无排除域名', 'No excluded domains yet')) + '</div>';
			}
			var filtered = adExclState.filter(function(d) { return !q || d.indexOf(q) >= 0; });
			if (!filtered.length) {
				return '<div class="zora-ad-excl-empty">' + esc(L('没有匹配的域名', 'No matching domains')) + '</div>';
			}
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
			var list = Array.isArray(groups) ? groups : [];
			var curStr = String(cur || '').trim();
			var seen = {};
			var opts = [];
			for (var gi = 0; gi < list.length; gi++) {
				var g = String(list[gi] || '').trim();
				if (!g || seen[g]) continue;
				seen[g] = true;
				opts.push(g);
			}
			if (curStr && !seen[curStr]) opts.unshift(curStr);
			return opts.map(function(g) {
				return '<option value="' + esc(g) + '"' + (g === curStr ? ' selected' : '') + '>' + esc(g) + '</option>';
			}).join('');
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
			var baseCaps = self.getCaps();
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
					: (writable
						? zi18n.t('dep.autodirect.mode_writable', { engine: engLabel })
						: ((zwidgets && typeof zwidgets.isSingboxOldVersion === 'function' && zwidgets.isSingboxOldVersion(mergedDep))
							? zi18n.t('dep.autodirect.mode_readonly', { engine: engLabel })
							: (mergedDep.mounted === true
								? zi18n.t('dep.autodirect.mode_readonly', { engine: engLabel })
								: ((mergedDep.mounted === false || String(mergedDep.mount_hint || '').trim())
									? zi18n.t('dep.autodirect.mode_unmounted', { engine: engLabel })
									: zi18n.t('dep.autodirect.mode_readonly', { engine: engLabel }))))));
			var depHtml = (!writable && depSt.status !== 'running' && zwidgets && typeof zwidgets.renderDepGuideHtml === 'function')
				? zwidgets.renderDepGuideHtml('autodirect', effCaps)
				: '';
			var adapter = String(mergedDep.adapter || '');
			var adapterTxt = '';
			if (adapter === 'mihomo_rule_provider' || adapter === 'singbox_rule_set') {
				var adapterLabel = adapter === 'mihomo_rule_provider' ? 'mihomo rule-provider' : 'sing-box rule_set';
				var provName = String(mergedDep.provider_name || '').trim();
				var provPath = String(mergedDep.provider_path || '').trim();
				var adapterBits = [adapterLabel];
				if (provName) adapterBits.push(provName);
				if (provPath) adapterBits.push(provPath);
				adapterTxt = L('规则适配器', 'Adapter') + ': ' + adapterBits.join(' · ');
			}
			return {
				avail: avail,
				writable: writable,
				engLabel: engLabel,
				mergedDep: mergedDep,
				effCaps: effCaps,
				modeCls: modeCls,
				modeTxt: modeTxt,
				depHtml: depHtml,
				adapterTxt: adapterTxt
			};
		};
		var adStatusInit = computeAdStatus(ad);
		var adModeCls = adStatusInit.modeCls;
		var adModeTxt = adStatusInit.modeTxt;
		var adHourOpts = '';
		for (var ah = 0; ah < 24; ah++) {
			var ahLabel = (ah < 10 ? '0' : '') + ah + ':00';
			adHourOpts += '<option value="' + ah + '"' + (ah === adHour ? ' selected' : '') + '>' + ahLabel + '</option>';
		}
		var dgHourRaw = ac.report_hour !== undefined ? Number(ac.report_hour) : 8;
		var dgHour = (isFinite(dgHourRaw) && dgHourRaw >= 0 && dgHourRaw <= 23) ? Math.floor(dgHourRaw) : 8;
		var dgHourOpts = '';
		for (var gh = 0; gh < 24; gh++) {
			var ghLabel = (gh < 10 ? '0' : '') + gh + ':00';
			dgHourOpts += '<option value="' + gh + '"' + (gh === dgHour ? ' selected' : '') + '>' + ghLabel + '</option>';
		}
		var adLastRun = (ad && ad.last_run && typeof ad.last_run === 'object') ? ad.last_run : {};
		var buildAdFailInner = function(lr) {
			if (!lr || lr.status !== 'failed') return '';
			var consec = Number(lr.consecutive_failures || 0);
			var errTxt = String(lr.error || '');
			var head = L('检测失败', 'Check failed') +
				(consec > 1 ? L('（连续 ' + consec + ' 次）', ' (' + consec + ' runs in a row)') : '');
			return '<strong>' + esc(head) + '</strong>' +
				(errTxt ? ' <span class="mono">' + esc(errTxt) + '</span>' : '');
		};
		var adFailing = adLastRun.status === 'failed';
		var adFailHtml = '<div class="zora-ad-fail-banner" id="zora-ad-set-fail" role="alert"' + (adFailing ? '' : ' hidden') + '>' +
			(adFailing ? buildAdFailInner(adLastRun) : '') +
		'</div>';
		var adHasLastRun = !!(adLastRun.updated || adLastRun.members_count != null || adLastRun.rejected_count != null);
		var adLastRunHtml = adHasLastRun
			? ('<div class="zora-muted-note mono zora-ad-set-summary" id="zora-ad-set-summary">' +
				esc(L('上次检查', 'Checked')) + ': ' +
				(adLastRun.updated ? esc(fmtTime(adLastRun.updated)) : esc(L('暂无记录', 'Never'))) +
				' · ' + esc(L('已直连 ' + (Number(adLastRun.members_count) || 0) + ' 条', (Number(adLastRun.members_count) || 0) + ' direct')) +
				' · ' + esc(L('已排除 ' + (Number(adLastRun.rejected_count) || 0) + ' 条', (Number(adLastRun.rejected_count) || 0) + ' rejected')) +
			'</div>')
			: '<div class="zora-muted-note mono zora-ad-set-summary" id="zora-ad-set-summary" hidden></div>';

		var dgSections = (ac.report_sections && typeof ac.report_sections === 'object') ? ac.report_sections : {};
		var dgSecOn = function(k, fb) { return dgSections[k] === undefined ? fb : !!dgSections[k]; };
		var dgDays = Array.isArray(ac.report_days) ? ac.report_days.map(Number) : [1, 2, 3, 4, 5, 6, 7];
		var dgMode = (ac.report_mode === 'anomaly_only') ? 'anomaly_only' : 'always';
		var dgFormat = (ac.report_format === 'detailed') ? 'detailed' : 'compact';
		var dayLabels = [L('周一', 'Mon'), L('周二', 'Tue'), L('周三', 'Wed'), L('周四', 'Thu'), L('周五', 'Fri'), L('周六', 'Sat'), L('周日', 'Sun')];
		var NT_ALERT_EVENTS = ['auto_block', 'final_fallback', 'dep_down', 'sys_alert', 'qos_alert', 'autodirect_change'];
		var NT_DIGEST_EVENTS = ['daily_report', 'autodirect_patrol'];
		var ntPresetOf = function(evs) {
			if (!Array.isArray(evs) || !evs.length) return 'all';
			var norm = function(a) { return a.slice().sort().join(','); };
			if (norm(evs) === norm(NT_ALERT_EVENTS)) return 'alerts';
			if (norm(evs) === norm(NT_DIGEST_EVENTS)) return 'digest';
			return 'custom';
		};
		var ntPresetLabel = function(p) {
			return p === 'all' ? L('全部事件', 'All events') : p === 'alerts' ? L('仅告警', 'Alerts only')
				: p === 'digest' ? L('仅日报/摘要', 'Digest only') : L('自定义', 'Custom');
		};
		var dgSecDefs = [
			{ k: 'traffic', t: L('流量总览', 'Traffic Overview'), fb: true },
			{ k: 'top_clients', t: L('Top 终端', 'Top Clients'), fb: true },
			{ k: 'autodirect', t: L('自动直连摘要', 'Auto-Direct Summary'), fb: true },
			{ k: 'security', t: L('安全与新设备', 'Security & New Devices'), fb: true },
			{ k: 'dns_block', t: L('DNS 拦截', 'DNS Blocks'), fb: false },
			{ k: 'proxy_ledger', t: L('代理账本', 'Proxy Ledger'), fb: false },
			{ k: 'apps', t: L('应用统计', 'Apps'), fb: false },
			{ k: 'health', t: L('系统健康', 'System Health'), fb: false }
		];
		var adDepHtml = '<div id="zora-ad-set-dep-wrap"' + (adStatusInit.depHtml ? '' : ' hidden') + '>' + adStatusInit.depHtml + '</div>';
		var adAdapterHtml = '<div class="zora-muted-note mono zora-ad-set-summary" id="zora-ad-set-adapter"' + (adStatusInit.adapterTxt ? '' : ' hidden') + '>' +
			esc(adStatusInit.adapterTxt) +
		'</div>';
		var adDisAttr = adAvail ? '' : ' disabled';

		var adNotifyBits = [];
		if (evMap.autodirect_change !== false) adNotifyBits.push(L('变动即时', 'Changes'));
		if (evMap.autodirect_patrol === true) adNotifyBits.push(L('自动直连完整摘要', 'Auto-Direct summary'));
		if (dgSecOn('autodirect', true)) adNotifyBits.push(L('并入日报', 'In digest'));
		var adNotifyTxt = adNotifyBits.length ? adNotifyBits.join(' + ') : L('已关闭', 'Off');
		var adNotifyHtml = '<div class="zora-muted-note mono zora-ad-set-summary" id="zora-ad-notify-summary">' +
			esc(L('通知路由', 'Notify')) + ': <a href="#zora-nt-hub-card" style="color:var(--accent-bright);text-decoration:none;"><span class="badge-pill is-xs">' + esc(adNotifyTxt) + '</span></a>' +
			'</div>';

		this.bodyEl.innerHTML =
			'<div class="zora-settings-grid">' +
				/* Left Column: Notification Hub + Auto-Direct */
				'<div class="zora-settings-stack">' +
					'<article class="bento-card zora-set-card" id="zora-nt-hub-card">' +
						'<div class="card-head">' +
							'<div style="min-width:0;flex:1;">' +
								'<h2 class="card-title">' + esc(L('通知中心', 'Notification Hub')) + '</h2>' +
								'<p class="zora-card-desc">' + esc(L('管理 Bark / Webhook / Telegram 渠道、全局事件开关与渠道级分流', 'Manage Bark / Webhook / Telegram channels, global events, and per-channel routing')) + '</p>' +
							'</div>' +
						'</div>' +
						'<div class="zora-set-stack">' +
							'<div class="zora-form-grid-2">' +
								'<label class="zora-field"><span>' + esc(L('渠道类型', 'Channel Type')) + '</span><select class="zora-select" id="zora-nt-type"><option value="bark">' + esc(L('Bark (iOS 推送)', 'Bark (iOS Push)')) + '</option><option value="webhook">Webhook (JSON POST)</option><option value="telegram">Telegram Bot</option></select></label>' +
								'<label class="zora-field"><span>' + esc(L('备注名称', 'Label')) + '</span><input type="text" class="zora-input" id="zora-nt-name" placeholder="' + esc(L('例如：iPhone Bark', 'e.g. iPhone Bark')) + '"></label>' +
							'</div>' +
							'<div id="zora-nt-url-wrap"><label class="zora-field"><span>' + esc(L('推送 URL', 'Push URL')) + '</span><input type="text" class="zora-input mono" id="zora-nt-url" placeholder="https://api.day.app/YOUR_KEY/"></label></div>' +
							'<div id="zora-nt-tg-wrap" hidden class="zora-form-grid-2">' +
								'<label class="zora-field"><span>Bot Token</span><input type="text" class="zora-input mono" id="zora-nt-token" placeholder="123456:ABC-DEF..."></label>' +
								'<label class="zora-field"><span>Chat ID</span><input type="text" class="zora-input mono" id="zora-nt-chat" placeholder="987654321"></label>' +
							'</div>' +
							'<div class="zora-btn-row"><button type="button" class="btn-tactile" id="zora-nt-add">+ ' + esc(L('添加渠道', 'Add Channel')) + '</button></div>' +
							'<div class="zora-list-stack">' +
								(channels.length ? channels.map(function(c) {
									var tgt = c.type === 'telegram' ? ('chat ' + (c.chat || '?')) : (c.url || '');
									var chName = cleanChannelName(c.name);
									var evs = Array.isArray(c.events) ? c.events : [];
									var preset = ntPresetOf(evs);
									var evChecks = evNames.map(function(ev) {
										var on = evs.length === 0 || evs.indexOf(ev) >= 0;
										return '<button type="button" class="micro-pill zora-toggle-chip' + (on ? ' is-on' : '') + '" data-nt-ch-ev="' + esc(ev) + '" data-nt-ch-id="' + esc(c.id) + '" aria-pressed="' + (on ? 'true' : 'false') + '"><span class="zora-toggle-box" aria-hidden="true">' + TOGGLE_CHECK_SVG + '</span><span>' + esc(notifyEventLabels[ev] || ev) + '</span></button>';
									}).join('');
									var presetBtn = function(key, label) {
										return '<button type="button" class="micro-pill is-xs' + (preset === key ? ' is-on' : '') + '" data-nt-preset="' + key + '" data-nt-ch-id="' + esc(c.id) + '" aria-pressed="' + (preset === key ? 'true' : 'false') + '">' + esc(label) + '</button>';
									};
									return '<div class="zora-nt-channel" data-nt-ch-wrap="' + esc(c.id) + '">' +
										'<div class="zora-compact-row">' +
											'<div class="zora-compact-main">' +
												'<span class="badge-pill ' + (c.enabled ? 'is-ok' : '') + '">' + esc(c.type) + '</span>' +
												(chName ? '<strong>' + esc(chName) + '</strong>' : '') +
												'<span class="zora-muted-note mono" title="' + esc(String(tgt)) + '" style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;max-width:190px;display:inline-block;vertical-align:bottom;">' + esc(String(tgt)) + '</span>' +
												'<span class="badge-pill is-xs" data-nt-route-lbl="' + esc(c.id) + '" style="flex-shrink:0;">' + esc(ntPresetLabel(preset)) + '</span>' +
											'</div>' +
											'<div class="zora-compact-actions">' +
												'<button type="button" class="btn-ghost" data-nt-test="' + esc(c.id) + '">' + esc(L('测试', 'Test')) + '</button>' +
												'<button type="button" class="btn-ghost" data-nt-route="' + esc(c.id) + '" aria-expanded="false">' + esc(L('分流', 'Route')) + '</button>' +
												'<button type="button" class="btn-ghost" data-nt-tog="' + esc(c.id) + '" data-nt-en="' + (c.enabled ? '0' : '1') + '">' + esc(c.enabled ? L('暂停', 'Pause') : L('启用', 'Enable')) + '</button>' +
												'<button type="button" class="btn-ghost is-danger-txt" data-nt-del="' + esc(c.id) + '">' + esc(L('删除', 'Delete')) + '</button>' +
											'</div>' +
										'</div>' +
										'<div class="zora-collapse" data-nt-route-panel="' + esc(c.id) + '" aria-hidden="true" inert>' +
											'<div class="zora-collapse-inner">' +
												'<div class="zora-nt-route-panel">' +
													'<div class="zora-btn-row">' +
														presetBtn('all', L('全部', 'All')) +
														presetBtn('alerts', L('仅告警', 'Alerts only')) +
														presetBtn('digest', L('仅日报/摘要', 'Digest only')) +
													'</div>' +
													'<div class="zora-day-pills zora-toggle-group">' + evChecks + '</div>' +
													'<div class="zora-muted-note">' + esc(L('未选择则接收全部已开启事件；预设会立即保存到该渠道。', 'No selection receives all enabled events; presets save immediately for this channel.')) + '</div>' +
												'</div>' +
											'</div>' +
										'</div>' +
									'</div>';
								}).join('') : '<div class="zora-muted-note">' + esc(L('暂无通知渠道', 'No notification channels')) + '</div>') +
							'</div>' +
							'<div class="zora-divider"></div>' +
							'<div>' +
								'<div class="zora-field-label" style="margin:0;">' + esc(L('全局推送事件', 'Global Alert Events')) + '</div>' +
								'<p class="zora-muted-note" style="margin:2px 0 8px;">' + esc(L('全局开关决定哪些事件允许推送；每个渠道可再用「分流」缩小范围。', 'Global switches gate events; use Route on each channel to narrow further.')) + '</p>' +
								'<div class="zora-day-pills zora-toggle-group" id="zora-nt-events">' +
									evNames.map(function(ev) {
										var on = evMap[ev] !== false;
										return '<button type="button" class="micro-pill zora-toggle-chip' + (on ? ' is-on' : '') + '" data-nt-ev="' + esc(ev) + '" aria-pressed="' + (on ? 'true' : 'false') + '"><span class="zora-toggle-box" aria-hidden="true">' + TOGGLE_CHECK_SVG + '</span><span>' + esc(notifyEventLabels[ev] || ev) + '</span></button>';
									}).join('') +
								'</div>' +
								'<div class="zora-btn-row" style="margin-top:10px;">' +
									'<button type="button" class="btn-tactile is-primary" id="zora-nt-events-save">' + esc(L('保存事件开关', 'Save Events')) + '</button>' +
								'</div>' +
							'</div>' +
						'</div>' +
					'</article>' +

					'<article class="bento-card zora-set-card" id="zora-ad-set-card">' +
						'<div class="card-head">' +
							'<div style="min-width:0;flex:1;">' +
								'<div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">' +
									'<h2 class="card-title">' + esc(L('自动直连', 'Auto-Direct')) + '</h2>' +
									'<span class="badge-pill ' + adModeCls + '" id="zora-ad-set-badge">' + esc(adModeTxt) + '</span>' +
								'</div>' +
								'<p class="zora-card-desc">' + esc(L('自动检测掉入兜底代理的域名，可直连的切到直连', 'Patrols fallback-proxied domains and routes reachable ones direct')) + '</p>' +
							'</div>' +
							'<button type="button" class="zora-switch" id="zora-ad-set-en" role="switch" aria-checked="' + String(adEnabled) + '"' + adDisAttr + '></button>' +
						'</div>' +
						'<div class="zora-set-stack">' +
							adDepHtml +
							adAdapterHtml +
							adFailHtml +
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
									'<div class="zora-ad-excl-title">' +
										'<span class="zora-field-label">' + esc(L('排除域名', 'Excluded Domains')) + '</span>' +
										'<span class="badge-pill is-xs" id="zora-ad-excl-count">' + esc(adExclCountText()) + '</span>' +
									'</div>' +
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
							adNotifyHtml +
						'</div>' +
					'</article>' +
				'</div>' +

				/* Right Column: Daily Digest + Alert Thresholds */
				'<div class="zora-settings-stack">' +
					'<article class="bento-card zora-set-card" id="zora-dg-card">' +
						'<div class="card-head">' +
							'<div style="min-width:0;flex:1;">' +
								'<div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">' +
									'<h2 class="card-title">' + esc(L('每日日报', 'Daily Digest')) + '</h2>' +
									'<button type="button" class="zora-switch" id="zora-dg-en" role="switch" aria-checked="' + (evMap.daily_report !== false ? 'true' : 'false') + '" title="' + esc(L('启用或停用每日日报事件', 'Enable or disable daily report event')) + '"></button>' +
								'</div>' +
								'<p class="zora-card-desc">' + esc(L('每天在设定整点推送昨日 24 小时汇总；零流量自动跳过', 'Sends yesterday\u2019s 24h digest at the configured hour; zero-traffic days are skipped')) + '</p>' +
							'</div>' +
							'<div class="zora-btn-row">' +
								'<button type="button" class="btn-tactile" id="zora-dg-preview">' + esc(L('预览', 'Preview')) + '</button>' +
								'<button type="button" class="btn-tactile" id="zora-ac-test-report">' + esc(L('试发', 'Send Test')) + '</button>' +
							'</div>' +
						'</div>' +
						'<div class="zora-set-stack">' +
							'<p class="zora-muted-note" style="margin:0;">' +
								esc(L('上次已发: ', 'Last sent: ')) + '<span class="mono">' + esc(lastReportDay || L('暂无', 'None')) + '</span>' +
							'</p>' +
							'<div class="zora-form-grid-2">' +
								'<label class="zora-field"><span>' + esc(L('发送时间 (次日 0–23 时)', 'Digest Hour (Next Day 0–23)')) + '</span><select class="zora-select tabular" id="zora-ac-hour">' + dgHourOpts + '</select></label>' +
								'<label class="zora-field"><span>' + esc(L('Top N 数量 (1–10)', 'Top N (1–10)')) + '</span>' + zui.buildStepperHtml({ id: 'zora-ac-top', min: 1, max: 10, step: 1, value: ac.report_top !== undefined ? ac.report_top : 3 }) + '</label>' +
							'</div>' +
							'<div class="zora-form-grid-2">' +
								'<div><div class="zora-field-label" style="margin-bottom:6px;">' + esc(L('消息格式', 'Message Format')) + '</div>' +
									'<div class="seg-control" id="zora-dg-format">' +
										'<button type="button" class="seg-btn' + (dgFormat === 'compact' ? ' is-active' : '') + '" data-dg-format="compact">' + esc(L('精简', 'Compact')) + '</button>' +
										'<button type="button" class="seg-btn' + (dgFormat === 'detailed' ? ' is-active' : '') + '" data-dg-format="detailed">' + esc(L('详细', 'Detailed')) + '</button>' +
									'</div>' +
								'</div>' +
								'<div><div class="zora-field-label" style="margin-bottom:6px;">' + esc(L('发送模式', 'Delivery Mode')) + '</div>' +
									'<div class="seg-control" id="zora-dg-mode">' +
										'<button type="button" class="seg-btn' + (dgMode === 'always' ? ' is-active' : '') + '" data-dg-mode="always">' + esc(L('每天发送', 'Always')) + '</button>' +
										'<button type="button" class="seg-btn' + (dgMode === 'anomaly_only' ? ' is-active' : '') + '" data-dg-mode="anomaly_only">' + esc(L('仅异常', 'Anomaly only')) + '</button>' +
									'</div>' +
								'</div>' +
							'</div>' +
							'<div>' +
								'<div class="zora-field-label" style="margin-bottom:6px;">' + esc(L('发送星期', 'Send Days')) + '</div>' +
								'<div class="zora-day-pills zora-toggle-group" id="zora-dg-days">' +
									dayLabels.map(function(dl, idx) {
										var on = dgDays.indexOf(idx + 1) >= 0;
										return '<button type="button" class="micro-pill zora-toggle-chip' + (on ? ' is-on' : '') + '" data-dg-day="' + (idx + 1) + '" aria-pressed="' + (on ? 'true' : 'false') + '">' + esc(dl) + '</button>';
									}).join('') +
								'</div>' +
							'</div>' +
							'<div>' +
								'<div class="zora-field-label" style="margin-bottom:6px;">' + esc(L('包含内容模块', 'Content Sections')) + '</div>' +
								'<div class="zora-chip-toggles" id="zora-dg-sections">' +
									dgSecDefs.map(function(sec) {
										var on = dgSecOn(sec.k, sec.fb);
										return '<label class="zora-check-pill' + (on ? ' is-on' : '') + '"><input type="checkbox" data-dg-sec="' + esc(sec.k) + '" ' + (on ? 'checked' : '') + '><span>' + esc(sec.t) + '</span></label>';
									}).join('') +
								'</div>' +
							'</div>' +
							'<div class="zora-collapse" id="zora-dg-preview-box" aria-hidden="true" inert>' +
								'<div class="zora-collapse-inner">' +
									'<div class="zora-dg-preview-box">' +
										'<div class="zora-field-label" id="zora-dg-preview-title"></div>' +
										'<pre class="zora-dg-preview-body mono" id="zora-dg-preview-body"></pre>' +
										'<div class="zora-muted-note mono" id="zora-dg-preview-meta"></div>' +
									'</div>' +
								'</div>' +
							'</div>' +
							'<div class="zora-btn-row">' +
								'<button type="button" class="btn-tactile is-primary" id="zora-dg-save">' + esc(L('保存日报设置', 'Save Digest Settings')) + '</button>' +
							'</div>' +
						'</div>' +
					'</article>' +

					'<article class="bento-card zora-set-card" id="zora-ac-card">' +
						'<div class="card-head">' +
							'<div style="min-width:0;flex:1;">' +
								'<h2 class="card-title">' + esc(L('系统告警阈值', 'Alert Thresholds')) + '</h2>' +
								'<p class="zora-card-desc">' + esc(L('Conntrack、可用内存、OOM 与 QoSmate 1:11 丢包的故障阈值', 'Fault thresholds for conntrack, free memory, OOM, and QoSmate 1:11 drops')) + '</p>' +
							'</div>' +
						'</div>' +
						'<div class="zora-set-stack">' +
							'<div class="zora-form-grid-2">' +
								'<label class="zora-field"><span>' + esc(L('CT 阈值 (%)', 'Conntrack (%)')) + '</span><input type="number" class="zora-input" id="zora-ac-ct" min="20" max="99" value="' + esc(ac.ct_pct !== undefined ? ac.ct_pct : 80) + '"></label>' +
								'<label class="zora-field"><span>' + esc(L('可用内存 (MB)', 'Min Free Mem (MB)')) + '</span><input type="number" class="zora-input" id="zora-ac-mem" min="32" max="1500" value="' + esc(ac.mem_avail_mb !== undefined ? ac.mem_avail_mb : 200) + '"></label>' +
								'<label class="zora-field"><span>' + esc(L('冷却时间 (分)', 'Cooldown (min)')) + '</span><input type="number" class="zora-input" id="zora-ac-syscd" min="5" max="1440" value="' + esc(ac.sys_cooldown_min !== undefined ? ac.sys_cooldown_min : 30) + '"></label>' +
								'<label class="zora-field"><span>' + esc(L('1:11 丢包阈值', '1:11 Drop Min')) + '</span><input type="number" class="zora-input" id="zora-ac-qosdrop" min="1" max="1000" value="' + esc(ac.qos_rt_drop_min !== undefined ? ac.qos_rt_drop_min : 1) + '"></label>' +
							'</div>' +
							'<div class="zora-chip-toggles">' +
								'<label class="zora-check-pill' + (ac.oom_enabled !== false ? ' is-on' : '') + '"><input type="checkbox" id="zora-ac-oom" ' + (ac.oom_enabled !== false ? 'checked' : '') + '><span>' + esc(L('OOM 杀进程告警', 'OOM Kill Alert')) + '</span></label>' +
								'<label class="zora-check-pill' + (ac.qos_check_down !== false ? ' is-on' : '') + '"><input type="checkbox" id="zora-ac-qosdn" ' + (ac.qos_check_down !== false ? 'checked' : '') + '><span>' + esc(L('QoSmate 掉线检测', 'QoSmate Down Check')) + '</span></label>' +
								'<input type="hidden" id="zora-ac-qoscd" value="' + esc(ac.qos_cooldown_min !== undefined ? ac.qos_cooldown_min : 30) + '">' +
							'</div>' +
							'<div class="zora-btn-row">' +
								'<button type="button" class="btn-tactile is-primary" id="zora-ac-save">' + esc(L('保存告警阈值', 'Save Thresholds')) + '</button>' +
							'</div>' +
						'</div>' +
					'</article>' +
				'</div>' +
			'</div>';
		this.bindNotifyEvents();

		/* Auto-Direct Exclude Domains searchable table */
		var adExclListEl = document.getElementById('zora-ad-excl-list');
		var adExclCountEl = document.getElementById('zora-ad-excl-count');
		var adExclSearchEl = document.getElementById('zora-ad-excl-search');
		var adExclInputEl = document.getElementById('zora-ad-excl-input');
		var adExclAddBtn = document.getElementById('zora-ad-excl-add-btn');
		var renderAdExclTable = function() {
			if (adExclListEl) adExclListEl.innerHTML = adExclTableHtml();
			if (adExclCountEl) adExclCountEl.textContent = adExclCountText();
		};
		var markAdExclDirty = function() {
			var sb = document.getElementById('zora-ad-set-save');
			if (sb) { sb.classList.add('is-dirty'); self.updateDirtyBar(); }
		};
		var addAdExclDomain = function(raw) {
			var clean = normalizeAdExclDomain(raw);
			if (!clean) { toast(L('请输入要排除的域名', 'Enter a domain to exclude'), 'warn'); return false; }
			if (!isValidAdExclDomain(clean)) { toast(L('域名格式无效（需包含点号，仅允许字母、数字、连字符）', 'Invalid domain (must contain a dot; letters, digits, hyphens only)'), 'warn'); return false; }
			if (adExclState.indexOf(clean) >= 0) { toast(L('该域名已在排除列表中: ' + clean, 'Domain already excluded: ' + clean), 'warn'); return false; }
			adExclState.push(clean);
			markAdExclDirty();
			renderAdExclTable();
			if (adExclInputEl) { adExclInputEl.value = ''; try { adExclInputEl.focus(); } catch (err) {} }
			toast(L('已添加排除域名: ' + clean, 'Excluded domain added: ' + clean), 'ok');
			return true;
		};
		if (adExclAddBtn) adExclAddBtn.addEventListener('click', function() { addAdExclDomain(adExclInputEl ? adExclInputEl.value : ''); });
		if (adExclInputEl) adExclInputEl.addEventListener('keydown', function(ev) {
			if (ev.key === 'Enter') { ev.preventDefault(); addAdExclDomain(adExclInputEl.value); }
		});
		if (adExclSearchEl) adExclSearchEl.addEventListener('input', function() {
			adExclSearch = String(adExclSearchEl.value || '').trim().toLowerCase();
			renderAdExclTable();
		});
		if (adExclListEl) adExclListEl.addEventListener('click', function(ev) {
			var btn = ev.target && ev.target.closest ? ev.target.closest('[data-ad-excl-remove]') : null;
			if (!btn) return;
			var domName = btn.getAttribute('data-ad-excl-remove') || '';
			var idx = adExclState.indexOf(domName);
			if (idx < 0) return;
			adExclState.splice(idx, 1);
			markAdExclDirty();
			renderAdExclTable();
			toast(L('已移除排除域名: ' + domName, 'Excluded domain removed: ' + domName), 'ok');
		});

		/* Auto-Direct Settings handlers */
		if (zwidgets && typeof zwidgets.bindDepGuideActions === 'function') zwidgets.bindDepGuideActions(this.bodyEl);
		var adCardEl = document.getElementById('zora-ad-set-card');
		if (adCardEl && !adAvail) {
			adCardEl.querySelectorAll('.zora-ad-set-grid input, .zora-ad-set-grid select, .zora-ad-set-grid button').forEach(function(el) {
				el.disabled = true;
			});
		}
		var adSw = document.getElementById('zora-ad-set-en');
		var syncAutoDirectUi = function(nextAd) {
			if (!nextAd || typeof nextAd !== 'object') return;
			if (self.notifyData) self.notifyData.autodirect = nextAd;
			if (self.ov && self.ov.zwidgets && self.ov.zwidgets.data) {
				self.ov.zwidgets.data.autodirect = nextAd;
			}
			var c = (nextAd.config && typeof nextAd.config === 'object') ? nextAd.config : nextAd;
			var enVal = (typeof c.enabled === 'boolean') ? c.enabled : !!nextAd.enabled;
			if (adSw) adSw.setAttribute('aria-checked', String(enVal));
			var setVal = function(id, v) {
				var el = document.getElementById(id);
				if (el && v != null) el.value = String(v);
			};
			var nextGroups = Array.isArray(nextAd.groups) ? nextAd.groups : adGroups;
			if (Array.isArray(nextAd.groups)) adGroups = nextAd.groups;
			var srcEl = document.getElementById('zora-ad-set-src');
			var tgtEl = document.getElementById('zora-ad-set-tgt');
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
				adExclState.length = 0;
				var exSeen = {};
				exList.forEach(function(x) {
					var clean = String(x || '').trim().toLowerCase();
					if (clean && !exSeen[clean]) { exSeen[clean] = true; adExclState.push(clean); }
				});
				if (typeof renderAdExclTable === 'function') renderAdExclTable();
			}
			var lr = (nextAd.last_run && typeof nextAd.last_run === 'object') ? nextAd.last_run : {};
			var failEl = document.getElementById('zora-ad-set-fail');
			if (failEl) {
				if (lr.status === 'failed') {
					failEl.hidden = false;
					failEl.innerHTML = buildAdFailInner(lr);
				} else {
					failEl.hidden = true;
					failEl.innerHTML = '';
				}
			}
			var sumEl = document.getElementById('zora-ad-set-summary');
			if (sumEl && (lr.updated || lr.members_count != null || lr.rejected_count != null)) {
				sumEl.hidden = false;
				sumEl.textContent =
					L('上次检查', 'Checked') + ': ' +
					(lr.updated ? fmtTime(lr.updated) : L('暂无记录', 'Never')) +
					' · ' + L('已直连 ' + (Number(lr.members_count) || 0) + ' 条', (Number(lr.members_count) || 0) + ' direct') +
					' · ' + L('已排除 ' + (Number(lr.rejected_count) || 0) + ' 条', (Number(lr.rejected_count) || 0) + ' rejected');
			}
		};
		var applyAutoDirectStatusUi = function(st) {
			if (!st || typeof st !== 'object') return null;
			var fields = pickAdStatusFields(st);
			var baseAd = (self.notifyData && self.notifyData.autodirect && typeof self.notifyData.autodirect === 'object') ? self.notifyData.autodirect : ad;
			var merged = Object.assign({}, baseAd, fields);
			if (st.available !== undefined) merged.available = !!st.available;
			else merged.available = !!(fields.writable || (fields.engine && fields.engine !== 'none') || baseAd.available);
			if (self.notifyData) self.notifyData.autodirect = merged;
			if (self.ov && self.ov.zwidgets && self.ov.zwidgets.data) {
				self.ov.zwidgets.data.autodirect = Object.assign({}, self.ov.zwidgets.data.autodirect || {}, merged);
			}
			var info = computeAdStatus(merged);
			adAvail = info.avail;
			adWritable = info.writable;
			var badgeEl = document.getElementById('zora-ad-set-badge');
			if (badgeEl) {
				badgeEl.className = 'badge-pill' + (info.modeCls ? (' ' + info.modeCls) : '');
				badgeEl.textContent = info.modeTxt;
			}
			var depWrap = document.getElementById('zora-ad-set-dep-wrap');
			if (depWrap) {
				depWrap.innerHTML = info.depHtml;
				depWrap.hidden = !info.depHtml;
				if (info.depHtml && zwidgets && typeof zwidgets.bindDepGuideActions === 'function') {
					zwidgets.bindDepGuideActions(depWrap);
				}
			}
			var adapterEl = document.getElementById('zora-ad-set-adapter');
			if (adapterEl) {
				adapterEl.textContent = info.adapterTxt;
				adapterEl.hidden = !info.adapterTxt;
			}
			if (adSw) adSw.disabled = !info.avail;
			var saveEl = document.getElementById('zora-ad-set-save');
			if (saveEl) saveEl.disabled = !info.avail;
			var dryEl = document.getElementById('zora-ad-set-dry');
			if (dryEl) dryEl.disabled = !info.writable;
			var runEl = document.getElementById('zora-ad-set-run');
			if (runEl) runEl.disabled = !info.writable;
			if (self.ov && self.ov.zwidgets && typeof self.ov.zwidgets.updateAutoDirect === 'function') {
				self.ov.zwidgets.updateAutoDirect();
			}
			return info;
		};

		if (adSw) {
			var adSwBusy = false;
			adSw.addEventListener('click', function() {
				if (adSwBusy || !adAvail || adSw.disabled) return;
				var prev = adSw.getAttribute('aria-checked') === 'true';
				var next = !prev;
				adSwBusy = true;
				adSw.setAttribute('aria-checked', String(next));
				zrpc.callAutoDirectAct('set_enabled', next ? '1' : '0').then(function() {
					if (self.notifyData && self.notifyData.autodirect) {
						self.notifyData.autodirect.enabled = next;
						if (self.notifyData.autodirect.config) self.notifyData.autodirect.config.enabled = next;
					}
					if (self.ov && self.ov.zwidgets && self.ov.zwidgets.data && self.ov.zwidgets.data.autodirect) {
						self.ov.zwidgets.data.autodirect.enabled = next;
					}
					toast(next ? L('已开启每日自动直连检查', 'Auto-Direct daily check enabled') : L('已关闭每日自动直连检查', 'Auto-Direct daily check disabled'), 'ok');
				}).catch(function(e) {
					adSw.setAttribute('aria-checked', String(prev));
					toast(e.message || L('切换失败', 'Toggle failed'), 'danger');
				}).finally(function() { adSwBusy = false; });
			});
		}

		var adSaveBtn = document.getElementById('zora-ad-set-save');
		if (adSaveBtn) {
			adSaveBtn.addEventListener('click', function() {
				if (!adAvail || adSaveBtn.disabled) return;
				var adSpecs = [
					{ id: 'zora-ad-set-hour',    key: 'run_hour',      min: 0,   max: 23,  intOnly: true,  label: L('每日检查时间', 'Daily Check Hour') },
					{ id: 'zora-ad-set-maxnew',  key: 'max_new',       min: 1,   max: 200, intOnly: true,  label: L('单次新探上限', 'Max New Probes') },
					{ id: 'zora-ad-set-retest',  key: 'retest_max',    min: 0,   max: 100, intOnly: true,  label: L('疑似复测上限', 'Max Retests') },
					{ id: 'zora-ad-set-retry',   key: 'retry_days',    min: 1,   max: 90,  intOnly: true,  label: L('失败冷却 (天)', 'Failure Cooldown') },
					{ id: 'zora-ad-set-tls',     key: 'tls_max',       min: 0.5, max: 30,  intOnly: false, label: L('TLS 耗时阈值', 'TLS Threshold') },
					{ id: 'zora-ad-set-timeout', key: 'probe_timeout', min: 3,   max: 60,  intOnly: true,  label: L('单次超时 (秒)', 'Probe Timeout') }
				];
				var srcEl = document.getElementById('zora-ad-set-src');
				var tgtEl = document.getElementById('zora-ad-set-tgt');
				var srcGrp = srcEl ? String(srcEl.value || '').trim() : adSrcGrp;
				var tgtGrp = tgtEl ? String(tgtEl.value || '').trim() : adTgtGrp;
				if (!srcGrp || srcGrp.length > 64 || /\s/.test(srcGrp)) {
					toast(L('来源分组名称无效（非空、不超过 64 字符、不含空白）', 'Invalid source group (non-empty, <= 64 chars, no whitespace)'), 'warn');
					if (srcEl) { try { srcEl.focus(); } catch (err) {} }
					return;
				}
				if (!tgtGrp || tgtGrp.length > 64 || /\s/.test(tgtGrp)) {
					toast(L('目标分组名称无效（非空、不超过 64 字符、不含空白）', 'Invalid target group (non-empty, <= 64 chars, no whitespace)'), 'warn');
					if (tgtEl) { try { tgtEl.focus(); } catch (err) {} }
					return;
				}
				var payload = {
					enabled: adSw ? (adSw.getAttribute('aria-checked') === 'true') : adEnabled,
					source_group: srcGrp,
					target_group: tgtGrp
				};
				for (var ai = 0; ai < adSpecs.length; ai++) {
					var sp = adSpecs[ai];
					var el = document.getElementById(sp.id);
					var raw = el ? String(el.value || '').trim() : '';
					var num = raw !== '' ? Number(raw) : NaN;
					if (!isFinite(num) || num < sp.min || num > sp.max) {
						toast(L(sp.label + ' 需在 ' + sp.min + '–' + sp.max + ' 范围内', sp.label + ' must be between ' + sp.min + ' and ' + sp.max), 'warn');
						if (el) { try { el.focus(); } catch (err) {} }
						return;
					}
					payload[sp.key] = sp.intOnly ? Math.round(num) : (Math.round(num * 10) / 10);
				}
				payload.exclude = adExclState.slice();

				adSaveBtn.disabled = true;
				zrpc.callAutoDirectAct('set_config', JSON.stringify(payload)).then(function() {
					adSaveBtn.classList.remove('is-dirty'); self.updateDirtyBar();
					toast(L('自动直连配置已保存', 'Auto-Direct settings saved'), 'ok');
					return Promise.all([
						zrpc.callAutoDirectView().catch(function() { return null; }),
						zrpc.callAutoDirectStatus().catch(function() { return null; })
					]);
				}).then(function(pair) {
					var nextAd = pair && pair[0];
					var nextSt = pair && pair[1];
					if (nextAd && nextAd.success !== false) {
						if (nextSt && nextSt.success !== false) nextAd = Object.assign({}, nextAd, pickAdStatusFields(nextSt));
						syncAutoDirectUi(nextAd);
						applyAutoDirectStatusUi(nextAd);
					} else if (self.notifyData && self.notifyData.autodirect) {
						self.notifyData.autodirect.enabled = payload.enabled;
						self.notifyData.autodirect.run_hour = payload.run_hour;
						self.notifyData.autodirect.config = payload;
						if (nextSt && nextSt.success !== false) Object.assign(self.notifyData.autodirect, pickAdStatusFields(nextSt));
						syncAutoDirectUi(self.notifyData.autodirect);
						applyAutoDirectStatusUi(self.notifyData.autodirect);
					} else if (nextSt && nextSt.success !== false) {
						applyAutoDirectStatusUi(nextSt);
					}
				}).catch(function(e) {
					toast(e.message || L('保存自动直连配置失败', 'Failed to save Auto-Direct settings'), 'danger');
				}).finally(function() {
					adSaveBtn.disabled = !adAvail;
				});
			});
		}

		var adDryBtn = document.getElementById('zora-ad-set-dry');
		if (adDryBtn) {
			adDryBtn.addEventListener('click', function() {
				adDryBtn.disabled = true;
				zrpc.callAutoDirectAct('dry_run', '').then(function() {
					toast(L('已开始模拟检测，可在首页「自动直连」卡片查看结果', 'Preview started; check results in the Auto-Direct card on Overview'), 'ok');
				}).catch(function(e) {
					toast(e.message || L('模拟检测失败', 'Preview failed'), 'danger');
				}).finally(function() {
					adDryBtn.disabled = false;
				});
			});
		}

		var adRunBtn = document.getElementById('zora-ad-set-run');
		if (adRunBtn) {
			adRunBtn.addEventListener('click', function() {
				adRunBtn.disabled = true;
				zrpc.callAutoDirectAct('run', '').then(function() {
					toast(L('已开始自动直连检查（后台运行）', 'Auto-Direct check started in background'), 'ok');
				}).catch(function(e) {
					toast(e.message || L('启动检查失败', 'Failed to start check'), 'danger');
				}).finally(function() {
					adRunBtn.disabled = !adWritable;
				});
			});
		}

		var adStatusBtn = document.getElementById('zora-ad-set-status');
		if (adStatusBtn) {
			adStatusBtn.addEventListener('click', function() {
				adStatusBtn.disabled = true;
				zrpc.callAutoDirectStatus().then(function(st) {
					var info = applyAutoDirectStatusUi(st);
					toast(info ? info.modeTxt : L('已刷新规则适配器状态', 'Adapter status refreshed'), info && info.writable ? 'ok' : 'info');
				}).catch(function(e) {
					toast(e.message || L('刷新状态失败', 'Failed to refresh status'), 'danger');
				}).finally(function() {
					adStatusBtn.disabled = false;
				});
			});
		}

		var ntType = document.getElementById('zora-nt-type');
		var ntUrlWrap = document.getElementById('zora-nt-url-wrap');
		var ntTgWrap = document.getElementById('zora-nt-tg-wrap');
		if (ntType) {
			ntType.addEventListener('change', function() {
				var isTg = ntType.value === 'telegram';
				ntUrlWrap.hidden = isTg;
				ntTgWrap.hidden = !isTg;
			});
		}

		var ntAdd = document.getElementById('zora-nt-add');
		if (ntAdd) {
			ntAdd.addEventListener('click', function() {
				var type = ntType.value;
				var name = document.getElementById('zora-nt-name').value.trim();
				var url = document.getElementById('zora-nt-url').value.trim();
				var token = document.getElementById('zora-nt-token').value.trim();
				var chat = document.getElementById('zora-nt-chat').value.trim();
				ntAdd.disabled = true;
				zrpc.callNotifyAdd(type, name, url, token, chat).then(function(res) {
					if (res && res.success === false) throw new Error(res.error || L('添加失败', 'Add failed'));
					toast(L('已添加通知渠道', 'Notification channel added'), 'ok');
					self.renderNotify(true);
				}).catch(function(e) {
					ntAdd.disabled = false;
					toast(e.message || L('添加失败', 'Add failed'), 'danger');
				});
			});
		}

		this.bodyEl.querySelectorAll('[data-nt-test]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				btn.disabled = true;
				zrpc.callNotifyTest(btn.getAttribute('data-nt-test')).then(function(res) {
					if (res && res.success === false) throw new Error(res.error || L('测试发送失败', 'Test failed'));
					toast(L('测试消息已发送', 'Test alert sent'), 'ok');
				}).catch(function(e) {
					toast(e.message || L('发送失败', 'Send failed'), 'danger');
				}).finally(function() { btn.disabled = false; });
			});
		});

		this.bodyEl.querySelectorAll('[data-nt-tog]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				zrpc.callNotifyToggle(btn.getAttribute('data-nt-tog'), btn.getAttribute('data-nt-en')).then(function() {
					toast(L('已更新通知渠道状态', 'Channel status updated'), 'ok');
					self.renderNotify(true);
				}).catch(function(e) { toast(e.message || L('操作失败', 'Operation failed'), 'danger'); });
			});
		});

		this.bodyEl.querySelectorAll('[data-nt-del]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				zrpc.callNotifyDel(btn.getAttribute('data-nt-del')).then(function() {
					toast(L('已删除通知渠道', 'Channel deleted'), 'ok');
					self.renderNotify(true);
				}).catch(function(e) { toast(e.message || L('删除失败', 'Delete failed'), 'danger'); });
			});
		});

		var dgEnSwitch = document.getElementById('zora-dg-en');
		var dailyEventBtn = self.bodyEl.querySelector('#zora-nt-events [data-nt-ev="daily_report"]');
		var syncDailyDigestToggle = function(on) {
			if (dgEnSwitch) dgEnSwitch.setAttribute('aria-checked', on ? 'true' : 'false');
			if (dailyEventBtn) {
				dailyEventBtn.classList.toggle('is-on', !!on);
				dailyEventBtn.setAttribute('aria-pressed', on ? 'true' : 'false');
			}
		};
		var collectGlobalEvents = function() {
			var picked = [];
			self.bodyEl.querySelectorAll('#zora-nt-events [data-nt-ev].is-on').forEach(function(b) {
				picked.push(b.getAttribute('data-nt-ev'));
			});
			return picked;
		};
		var getPersistedEventMap = function() {
			var src = (self.notifyData && self.notifyData.notify && self.notifyData.notify.events) || evMap || {};
			var out = {};
			evNames.forEach(function(ev) { out[ev] = src[ev] !== false; });
			return out;
		};
		var areEventsDirty = function() {
			var persisted = getPersistedEventMap();
			var picked = collectGlobalEvents();
			for (var i = 0; i < evNames.length; i++) {
				var ev = evNames[i];
				if ((picked.indexOf(ev) >= 0) !== persisted[ev]) return true;
			}
			return false;
		};
		var syncEventsDirty = function() {
			var evBtn = document.getElementById('zora-nt-events-save');
			if (evBtn) {
				evBtn.classList.toggle('is-dirty', areEventsDirty());
				self.updateDirtyBar();
			}
		};
		var updateLocalEventMap = function(picked) {
			evNames.forEach(function(ev) { evMap[ev] = picked.indexOf(ev) >= 0; });
			if (self.notifyData && self.notifyData.notify) {
				var em = self.notifyData.notify.events || {};
				evNames.forEach(function(ev) { em[ev] = evMap[ev]; });
				self.notifyData.notify.events = em;
			}
		};
		this.bodyEl.querySelectorAll('#zora-nt-events [data-nt-ev]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				var ev = btn.getAttribute('data-nt-ev');
				var next = !btn.classList.contains('is-on');
				btn.classList.toggle('is-on', next);
				btn.setAttribute('aria-pressed', next ? 'true' : 'false');
				if (ev === 'daily_report' && dgEnSwitch) {
					dgEnSwitch.setAttribute('aria-checked', next ? 'true' : 'false');
				}
				syncEventsDirty();
			});
		});
		if (dgEnSwitch) {
			var dgEnBusy = false;
			dgEnSwitch.addEventListener('click', function() {
				if (dgEnBusy) return;
				var prev = dgEnSwitch.getAttribute('aria-checked') === 'true';
				var next = !prev;
				var prevChipOn = dailyEventBtn ? dailyEventBtn.classList.contains('is-on') : prev;
				// Merge ONLY the daily_report bit against persisted events so unsaved chips in #zora-nt-events are never auto-saved.
				var persisted = getPersistedEventMap();
				persisted.daily_report = next;
				var nextPersisted = evNames.filter(function(ev) { return persisted[ev]; });
				dgEnBusy = true;
				dgEnSwitch.disabled = true;
				syncDailyDigestToggle(next);
				zrpc.callNotifyEvents(nextPersisted.join(',')).then(function() {
					updateLocalEventMap(nextPersisted);
					syncEventsDirty();
					toast(next ? L('每日日报事件已开启', 'Daily report event enabled') : L('每日日报事件已关闭', 'Daily report event disabled'), 'ok');
				}).catch(function(e) {
					if (dgEnSwitch) dgEnSwitch.setAttribute('aria-checked', prev ? 'true' : 'false');
					if (dailyEventBtn) {
						dailyEventBtn.classList.toggle('is-on', prevChipOn);
						dailyEventBtn.setAttribute('aria-pressed', prevChipOn ? 'true' : 'false');
					}
					syncEventsDirty();
					toast((e && e.message) || L('保存事件开关失败', 'Failed to save events'), 'danger');
				}).finally(function() {
					dgEnBusy = false;
					dgEnSwitch.disabled = false;
				});
			});
		}

		var refreshAdNotifySummary = function() {
			var box = document.getElementById('zora-ad-notify-summary');
			if (!box) return;
			var em = (self.notifyData && self.notifyData.notify && self.notifyData.notify.events) || evMap;
			var secMap = (self.notifyData && self.notifyData.alertCfg && self.notifyData.alertCfg.report_sections) || dgSections;
			var bits = [];
			if (em.autodirect_change !== false) bits.push(L('变动即时', 'Changes'));
			if (em.autodirect_patrol === true) bits.push(L('自动直连完整摘要', 'Auto-Direct summary'));
			if (secMap.autodirect !== false) bits.push(L('并入日报', 'In digest'));
			var badge = box.querySelector('.badge-pill');
			if (badge) badge.textContent = bits.length ? bits.join(' + ') : L('已关闭', 'Off');
		};
		var ntEvSave = document.getElementById('zora-nt-events-save');
		if (ntEvSave) {
			ntEvSave.addEventListener('click', function() {
				var picked = collectGlobalEvents();
				ntEvSave.disabled = true;
				zrpc.callNotifyEvents(picked.join(',')).then(function() {
					updateLocalEventMap(picked);
					syncDailyDigestToggle(picked.indexOf('daily_report') >= 0);
					refreshAdNotifySummary();
					ntEvSave.classList.remove('is-dirty');
					self.updateDirtyBar();
					toast(L('全局事件开关已保存', 'Global alert events saved'), 'ok');
				}).catch(function(e) {
					toast((e && e.message) || L('保存事件开关失败', 'Failed to save events'), 'danger');
				}).finally(function() {
					ntEvSave.disabled = false;
				});
			});
		}

		var updateChannelRouteUi = function(id, evs) {
			var sid = String(id);
			var wrap = self.bodyEl.querySelector('[data-nt-ch-wrap="' + sid + '"]');
			if (!wrap) return;
			var preset = ntPresetOf(evs);
			var lbl = wrap.querySelector('[data-nt-route-lbl]');
			if (lbl) lbl.textContent = ntPresetLabel(preset);
			wrap.querySelectorAll('[data-nt-preset]').forEach(function(b) {
				var on = b.getAttribute('data-nt-preset') === preset;
				b.classList.toggle('is-on', on);
				b.setAttribute('aria-pressed', on ? 'true' : 'false');
			});
			wrap.querySelectorAll('[data-nt-ch-ev]').forEach(function(b) {
				var ev = b.getAttribute('data-nt-ch-ev');
				var on = evs.length === 0 || evs.indexOf(ev) >= 0;
				b.classList.toggle('is-on', on);
				b.setAttribute('aria-pressed', on ? 'true' : 'false');
			});
			if (self.notifyData && self.notifyData.notify && self.notifyData.notify.channels) {
				self.notifyData.notify.channels.forEach(function(c) {
					if (String(c.id) === sid) c.events = evs.length ? evs.slice() : null;
				});
			}
		};

		this.bodyEl.querySelectorAll('[data-nt-route]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				var id = btn.getAttribute('data-nt-route');
				var panel = self.bodyEl.querySelector('[data-nt-route-panel="' + String(id) + '"]');
				if (!panel) return;
				var show = !panel.classList.contains('is-open');
				setCollapseOpen(panel, show);
				btn.setAttribute('aria-expanded', show ? 'true' : 'false');
			});
		});

		this.bodyEl.querySelectorAll('[data-nt-preset]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				var id = btn.getAttribute('data-nt-ch-id');
				var key = btn.getAttribute('data-nt-preset');
				var evs = key === 'all' ? [] : (key === 'alerts' ? NT_ALERT_EVENTS.slice() : NT_DIGEST_EVENTS.slice());
				btn.disabled = true;
				zrpc.callNotifyChannelSet(id, evs.length ? JSON.stringify(evs) : '').then(function() {
					updateChannelRouteUi(id, evs);
					toast(L('渠道分流已更新: ' + ntPresetLabel(key), 'Channel routing updated: ' + ntPresetLabel(key)), 'ok');
				}).catch(function(e) {
					toast((e && e.message) || L('更新渠道分流失败', 'Failed to update channel routing'), 'danger');
				}).finally(function() { btn.disabled = false; });
			});
		});

		this.bodyEl.querySelectorAll('[data-nt-ch-ev]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				var id = btn.getAttribute('data-nt-ch-id');
				var wrap = self.bodyEl.querySelector('[data-nt-ch-wrap="' + String(id) + '"]');
				if (!wrap) return;
				var wasOn = btn.classList.contains('is-on');
				btn.classList.toggle('is-on', !wasOn);
				btn.setAttribute('aria-pressed', !wasOn ? 'true' : 'false');
				var picked = [];
				wrap.querySelectorAll('[data-nt-ch-ev].is-on').forEach(function(b) { picked.push(b.getAttribute('data-nt-ch-ev')); });
				var total = wrap.querySelectorAll('[data-nt-ch-ev]').length;
				if (picked.length === 0) {
					btn.classList.add('is-on');
					btn.setAttribute('aria-pressed', 'true');
					toast(L('至少保留一个事件；如需接收全部请选择「全部」预设', 'Keep at least one event; choose All preset to receive everything'), 'warn');
					return;
				}
				var allOn = picked.length === total;
				var payload = allOn ? '' : JSON.stringify(picked);
				zrpc.callNotifyChannelSet(id, payload).then(function() {
					updateChannelRouteUi(id, allOn ? [] : picked);
				}).catch(function(e) {
					btn.classList.toggle('is-on', wasOn);
					btn.setAttribute('aria-pressed', wasOn ? 'true' : 'false');
					toast((e && e.message) || L('更新渠道分流失败', 'Failed to update channel routing'), 'danger');
				});
			});
		});

		this.bodyEl.querySelectorAll('.zora-check-pill input[type="checkbox"]').forEach(function(cb) {
			cb.addEventListener('change', function() {
				var lbl = cb.closest ? cb.closest('label') : null;
				if (lbl) lbl.classList.toggle('is-on', !!cb.checked);
			});
		});

		var markDigestDirty = function() {
			var dgBtn = document.getElementById('zora-dg-save');
			if (dgBtn && !dgBtn.disabled) { dgBtn.classList.add('is-dirty'); self.updateDirtyBar(); }
		};
		this.bodyEl.querySelectorAll('#zora-dg-format [data-dg-format], #zora-dg-mode [data-dg-mode]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				var parent = btn.parentNode;
				if (!parent) return;
				parent.querySelectorAll('.seg-btn').forEach(function(b) { b.classList.remove('is-active'); });
				btn.classList.add('is-active');
				markDigestDirty();
			});
		});

		this.bodyEl.querySelectorAll('#zora-dg-days [data-dg-day]').forEach(function(btn) {
			btn.addEventListener('click', function() {
				var next = !btn.classList.contains('is-on');
				btn.classList.toggle('is-on', next);
				btn.setAttribute('aria-pressed', next ? 'true' : 'false');
				markDigestDirty();
			});
		});

		var acVal = function(id, fb) {
			var el = document.getElementById(id);
			return (el && String(el.value || '') !== '') ? String(el.value) : String(fb);
		};
		var acChk = function(id) {
			var el = document.getElementById(id);
			return (el && el.checked) ? '1' : '0';
		};
		var collectThresholdFields = function() {
			return [
				acVal('zora-ac-ct', ac.ct_pct !== undefined ? ac.ct_pct : 80),
				acVal('zora-ac-mem', ac.mem_avail_mb !== undefined ? ac.mem_avail_mb : 200),
				acChk('zora-ac-oom'),
				acVal('zora-ac-syscd', ac.sys_cooldown_min !== undefined ? ac.sys_cooldown_min : 30),
				acChk('zora-ac-qosdn'),
				acVal('zora-ac-qosdrop', ac.qos_rt_drop_min !== undefined ? ac.qos_rt_drop_min : 1),
				acVal('zora-ac-qoscd', ac.qos_cooldown_min !== undefined ? ac.qos_cooldown_min : 30)
			];
		};
		var collectDigestHourTop = function() {
			return [
				acVal('zora-ac-hour', ac.report_hour !== undefined ? ac.report_hour : 8),
				acVal('zora-ac-top', ac.report_top !== undefined ? ac.report_top : 3)
			];
		};
		var collectReportOpts = function() {
			var days = [];
			self.bodyEl.querySelectorAll('#zora-dg-days [data-dg-day].is-on').forEach(function(b) {
				days.push(Number(b.getAttribute('data-dg-day')));
			});
			if (!days.length) days = [1, 2, 3, 4, 5, 6, 7];
			days.sort(function(a, b) { return a - b; });
			var modeBtn = self.bodyEl.querySelector('#zora-dg-mode .seg-btn.is-active');
			var formatBtn = self.bodyEl.querySelector('#zora-dg-format .seg-btn.is-active');
			var sections = {};
			self.bodyEl.querySelectorAll('#zora-dg-sections [data-dg-sec]').forEach(function(cb) {
				sections[cb.getAttribute('data-dg-sec')] = !!cb.checked;
			});
			var topN = Number(acVal('zora-ac-top', ac.report_top !== undefined ? ac.report_top : 3));
			if (!isFinite(topN)) topN = 3;
			topN = Math.max(1, Math.min(10, Math.round(topN)));
			return {
				report_days: days,
				report_mode: modeBtn ? modeBtn.getAttribute('data-dg-mode') : dgMode,
				report_format: formatBtn ? formatBtn.getAttribute('data-dg-format') : dgFormat,
				report_top: topN,
				report_sections: sections
			};
		};

		var acSave = document.getElementById('zora-ac-save');
		if (acSave) {
			acSave.addEventListener('click', function() {
				acSave.disabled = true;
				var fields = collectThresholdFields();
				var args = ['', ''].concat(fields);
				zrpc.callAlertCfgSet.apply(null, args).then(function() {
					if (self.notifyData) {
						var cur = self.notifyData.alertCfg || (self.notifyData.alertCfg = {});
						cur.ct_pct = Number(fields[0]);
						cur.mem_avail_mb = Number(fields[1]);
						cur.oom_enabled = fields[2] === '1';
						cur.sys_cooldown_min = Number(fields[3]);
						cur.qos_check_down = fields[4] === '1';
						cur.qos_rt_drop_min = Number(fields[5]);
						cur.qos_cooldown_min = Number(fields[6]);
					}
					acSave.classList.remove('is-dirty'); self.updateDirtyBar();
					toast(L('告警阈值已保存', 'Alert thresholds saved'), 'ok');
				}).catch(function(e) {
					toast((e && e.message) || L('保存失败', 'Save failed'), 'danger');
				}).finally(function() {
					acSave.disabled = false;
				});
			});
		}

		var dgSave = document.getElementById('zora-dg-save');
		if (dgSave) {
			dgSave.addEventListener('click', function() {
				dgSave.disabled = true;
				var ht = collectDigestHourTop();
				var ropts = collectReportOpts();
				var args = ht.concat(['', '', '', '', '', '', '']);
				args.push(JSON.stringify(ropts));
				zrpc.callAlertCfgSet.apply(null, args).then(function() {
					if (self.notifyData) {
						var cur = self.notifyData.alertCfg || (self.notifyData.alertCfg = {});
						cur.report_hour = Number(ht[0]);
						cur.report_top = ropts.report_top;
						cur.report_days = ropts.report_days;
						cur.report_mode = ropts.report_mode;
						cur.report_format = ropts.report_format;
						cur.report_sections = ropts.report_sections;
					}
					refreshAdNotifySummary();
					dgSave.classList.remove('is-dirty'); self.updateDirtyBar();
					toast(L('每日日报设置已保存', 'Daily Digest settings saved'), 'ok');
				}).catch(function(e) {
					toast((e && e.message) || L('保存失败', 'Save failed'), 'danger');
				}).finally(function() {
					dgSave.disabled = false;
				});
			});
		}

		var doPreview = function(btn) {
			var box = document.getElementById('zora-dg-preview-box');
			var titleEl = document.getElementById('zora-dg-preview-title');
			var bodyEl = document.getElementById('zora-dg-preview-body');
			var metaEl = document.getElementById('zora-dg-preview-meta');
			setCollapseOpen(box, true);
			if (titleEl) titleEl.textContent = L('正在生成预览…', 'Building preview...');
			if (bodyEl) bodyEl.textContent = '';
			if (metaEl) metaEl.textContent = '';
			if (btn) btn.disabled = true;
			zrpc.callDailyReportPreview(JSON.stringify(collectReportOpts())).then(function(res) {
				if (!res || res.success === false) throw new Error((res && res.error) || L('预览失败', 'Preview failed'));
				if (titleEl) titleEl.textContent = res.title || '';
				if (bodyEl) bodyEl.textContent = res.body || '';
				if (metaEl) {
					var m = res.meta || {};
					var parts = [];
					if (m.day || res.day) parts.push(L('日期: ', 'Day: ') + (m.day || res.day));
					if (m.format) parts.push(L('格式: ', 'Format: ') + m.format);
					parts.push(L('仅预览，未发送', 'Preview only, not sent'));
					metaEl.textContent = parts.join(' · ');
				}
			}).catch(function(e) {
				if (titleEl) titleEl.textContent = '';
				if (bodyEl) bodyEl.textContent = '';
				toast((e && e.message) || L('预览失败', 'Preview failed'), 'danger');
			}).finally(function() { if (btn) btn.disabled = false; });
		};
		var dgPreviewBtn = document.getElementById('zora-dg-preview');
		if (dgPreviewBtn) dgPreviewBtn.addEventListener('click', function() { doPreview(dgPreviewBtn); });

		var acTestReport = document.getElementById('zora-ac-test-report');
		if (acTestReport) {
			acTestReport.addEventListener('click', function() {
				acTestReport.disabled = true;
				zrpc.callDailyReportTest().then(function(res) {
					var sent = Number(res && res.sent) || 0;
					var label = (res && (res.title || res.day)) || '';
					if (sent > 0) {
						toast(L('已推送 ', 'Sent ') + label + L('（' + sent + ' 个渠道）', ' (' + sent + ' channel' + (sent === 1 ? '' : 's') + ')'), 'ok');
					} else {
						toast(L('已生成 ', 'Generated ') + label + L('，但未推送到任何渠道（请检查通知渠道或「每日流量日报」事件开关）', ', but 0 channels delivered (check enabled channels or Daily Report event toggle)'), 'warn');
					}
				}).catch(function(e) {
					toast((e && e.message) || L('试发日报失败', 'Test digest failed'), 'danger');
				}).then(function() {
					acTestReport.disabled = false;
				});
			});
		}
	}
});
