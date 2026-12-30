include $(TOPDIR)/rules.mk

PKG_NAME:=zora-core
PKG_VERSION:=4.4.0
PKG_RELEASE:=1

PKG_LICENSE:=Apache-2.0
PKG_LICENSE_FILES:=LICENSE
PKG_MAINTAINER:=rheatin

LUCI_TITLE:=Zora Core router control, traffic & QoS daemon
# Pure-Rust v4 zorad runtime (no Lua dependency).
# Optional plugins (sing-box, honk, openclash, qosmate, lucky, tcpdump, jq) degrade cleanly at runtime.
LUCI_DEPENDS:=+luci-base +rpcd +nftables +firewall4 +curl
LUCI_PKGARCH:=all

define Package/zora-core/conffiles
/etc/zora/autodirect.json
/etc/zora/autodirect-priority.txt
endef

# luci.mk copies root/ without preserving the execute bit, so restore modes explicitly.
define Package/zora-core/install
	$(call Package/luci/install/template,$(1),.)
	$(INSTALL_DIR) $(1)/usr/sbin $(1)/www/cgi-bin $(1)/etc/init.d
	$(INSTALL_BIN) $(PKG_BUILD_DIR)/root/usr/sbin/zora-autodirect $(1)/usr/sbin/
	$(INSTALL_BIN) $(PKG_BUILD_DIR)/root/usr/sbin/zora-update $(1)/usr/sbin/
	$(INSTALL_BIN) $(PKG_BUILD_DIR)/root/www/cgi-bin/zora-upload $(1)/www/cgi-bin/
	$(INSTALL_BIN) $(PKG_BUILD_DIR)/root/etc/init.d/zorad $(1)/etc/init.d/
	$(INSTALL_DIR) $(1)/usr/share/rpcd/acl.d $(1)/etc/zora
	$(INSTALL_DATA) $(PKG_BUILD_DIR)/root/usr/share/rpcd/acl.d/zora-core.json $(1)/usr/share/rpcd/acl.d/
	$(INSTALL_DATA) $(PKG_BUILD_DIR)/root/etc/zora/autodirect.json $(1)/etc/zora/
	$(INSTALL_DATA) $(PKG_BUILD_DIR)/root/etc/zora/autodirect-priority.txt $(1)/etc/zora/
endef

include $(TOPDIR)/feeds/luci/luci.mk

define Package/zora-core/postinst
#!/bin/sh
# Runs after package files are unpacked (apk: post-install, opkg: postinst).
[ -n "$${IPKG_INSTROOT}" ] || {
	mkdir -p /etc/zora /etc/zora/uploads /usr/share/nftables.d/ruleset-post
	[ -s /etc/zora/blocked_ips.json ] || echo '{}' > /etc/zora/blocked_ips.json
	[ -s /etc/zora/blocked.json ]     || echo '{}' > /etc/zora/blocked.json
	[ -s /etc/zora/names.json ]       || echo '{}' > /etc/zora/names.json
	if [ ! -s /etc/zora/features.json ]; then
		if [ -e /etc/zora/domains.json ] || [ -e /etc/zora/apps.json ] || [ -e /etc/zora/feeds.json ] || [ -e /etc/zora/gameqos.json ] || [ -e /etc/zora/domainblock.json ]; then
			echo '{"profile":"full","adblock":true,"feeds":true,"dns_learn":true,"dns_radar":true,"appid":true,"game_qos":true,"presence":true,"wg":true}' > /etc/zora/features.json
		else
			echo '{"profile":"light","adblock":false,"feeds":false,"dns_learn":false,"dns_radar":false,"appid":false,"game_qos":false,"presence":true,"wg":true}' > /etc/zora/features.json
		fi
	fi
	chmod 600 /etc/zora/*.json 2>/dev/null

	# LuCI logs the socket peer as the client; with a trusted proxy in front
	# that is the proxy. Teach its login log to use the forwarded address.
	if [ -x /usr/sbin/zorad ] && /usr/sbin/zorad realip-patch >/dev/null 2>&1; then
		/etc/init.d/uhttpd restart >/dev/null 2>&1 || true
	fi

	# Never touch fw4 or dnsmasq here (zero LAN interruption).
	/etc/init.d/rpcd reload >/dev/null 2>&1 || /etc/init.d/rpcd restart >/dev/null 2>&1 || true
	if [ -x /usr/sbin/zorad ] && [ -x /etc/init.d/zorad ] && /usr/sbin/zorad --version >/dev/null 2>&1; then
		/etc/init.d/zorad enable >/dev/null 2>&1 || true
		/etc/init.d/zorad restart >/dev/null 2>&1 || true
	fi

	echo "zora-core: installed"
}
exit 0
endef

define Package/zora-core/prerm
#!/bin/sh
[ -n "$${IPKG_INSTROOT}" ] || {
	if [ -x /etc/init.d/zorad ]; then
		/etc/init.d/zorad stop      >/dev/null 2>&1 || true
		/etc/init.d/zorad disable   >/dev/null 2>&1 || true
	fi
	if [ -f /usr/share/ucode/luci/dispatcher.uc.zora-orig ]; then
		mv /usr/share/ucode/luci/dispatcher.uc.zora-orig /usr/share/ucode/luci/dispatcher.uc
		/etc/init.d/uhttpd restart >/dev/null 2>&1 || true
	fi
	rm -f /usr/share/nftables.d/ruleset-post/90-zora-block.nft \
	      /usr/share/nftables.d/ruleset-post/92-zora-limit.nft \
	      /etc/zora/appqos.nft /etc/honk/inc/zora.dae \
	      /etc/sysctl.d/99-zora-ipv6.conf /tmp/zora-* /tmp/zora_*
	nft delete table inet zora_block >/dev/null 2>&1
	nft delete table inet zora_limit >/dev/null 2>&1
	nft delete table inet zora_tag   >/dev/null 2>&1
	fw4 reload >/dev/null 2>&1
}
exit 0
endef

define Package/zora-core/postrm
$(file <$(CURDIR)/postrm)
endef

# call BuildPackage - OpenWrt buildroot signature
$(eval $(call BuildPackage,zora-core))
