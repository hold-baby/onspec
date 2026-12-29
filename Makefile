.PHONY: dev test lint app install cert release-cert dmg release release-rehearsal icon site site-check i18n-check

dev: ## 调试运行（继承当前终端的屏幕录制授权），RUST_LOG=onspec=debug 看快捷键与点击日志
	RUST_LOG=onspec=debug cargo run

test: ## 单元测试（参考线模型、边缘检测、对齐检查）
	cargo test

lint: ## 格式检查 + clippy（警告即失败）
	cargo fmt --check
	cargo clippy --all-targets -- -D warnings

app: ## 打包 target/release/Onspec.app（只编本机芯片）
	bundle/make-app.sh

install: ## 从源码打包并安装 / 升级到 /Applications/Onspec.app（会先退出正在运行的 Onspec），装完自动打开
	bundle/install-local.sh

cert: ## 在登录钥匙串里建本机代码签名证书（只需一次；有了它升级不用重新授权屏幕录制）
	bundle/make-cert.sh

release-cert: ## 建对外发布用的签名证书（整个项目只做一次；之后运行是从备份导入。平时发布用不到，私钥在 GitHub 上）
	bundle/make-release-cert.sh

dmg: ## 出本机安装包，每种芯片一个：dist/Onspec-<版本>-apple-silicon.dmg、-intel.dmg（对外发布用 make release）
	bundle/make-dmg.sh

release: ## 发布：查一遍，打 tag 推上去，打包、签名、上传都在 GitHub 上做（见 bundle/release.sh 和 .github/workflows/release.yml）
	bundle/release.sh

release-rehearsal: ## 发布演练：走同样的流程，但不发出去
	bundle/release.sh rehearsal

icon: ## 重新生成 bundle/AppIcon.icns（改了 bundle/icon/make-icon.swift 后）
	bundle/icon/make-icns.sh

site: ## 本地打开官网 http://127.0.0.1:8787/（中文 /zh/）
	python3 scripts/serve-site.py 8787

site-check: ## 检查官网所有站内链接和锚点
	python3 scripts/check-links.py

i18n-check: ## 检查 src/ 里有没有没翻译的界面文案
	python3 scripts/i18n-check.py
