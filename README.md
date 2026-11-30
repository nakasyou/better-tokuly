<img src="assets/icon.svg" width="64" height="64" alt="">

# Tokuly

[![CI](https://github.com/fa0311/better-tokuly/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/fa0311/better-tokuly/actions/workflows/ci.yml)
[![Stack](https://github.com/fa0311/better-tokuly/actions/workflows/stack.yml/badge.svg?branch=main)](https://github.com/fa0311/better-tokuly/actions/workflows/stack.yml)
[![End to end](https://github.com/fa0311/better-tokuly/actions/workflows/e2e.yml/badge.svg?branch=main)](https://github.com/fa0311/better-tokuly/actions/workflows/e2e.yml)

友達と位置情報共有を楽しもう! — 位置情報共有・チャット・ノート・動画・ライブ・ショートがひとつになったスーパーアプリ。
Bump（旧 Zenly）のような地図を中心に、初代 Tokuly の機能をすべて引き継いで作り直しています。

> **開発中（アルファ版）です。** 毎日大きく変わります。リリースは [Releases](https://github.com/fa0311/better-tokuly/releases) にあります。

## いま動くもの

アプリ:

| 種別 | 状態 | 中身 |
|---|---|---|
| バックエンド（Rust） | 動作中 | 全機能の API とリアルタイム配信 |
| Web アプリ（PWA） | 動作中 | 全機能の画面、デッキ表示、管理画面、開発者向けページ |
| iOS / Android アプリ（Expo） | 動作中 | 下の機能の画面。一部の画面はアプリ内の Web 画面 |
| 配信スタジオ（Tauri） | 開発中 | ログイン、配信の作成、ストリームキー、チャット管理、いまの様子（[#29](https://github.com/fa0311/better-tokuly/issues/29)） |
| セルフホスト（Docker Compose） | 動作中 | `docker compose up -d` で全部入りの構成、[リリース](https://github.com/fa0311/better-tokuly/releases)ごとのイメージ |

機能（Web とモバイルの両方）:

| 種別 | 状態 | 中身 |
|---|---|---|
| 位置情報共有 | 動作中 | フレンドの地図、ゴーストモード、足あと、よく行く場所 |
| アカウント・プロフィール | 動作中 | パスキー・二段階認証、プロフ帳、フレンド・ブロック |
| チャット・通話 | 動作中 | DM、グループ、音声・ビデオ通話 |
| ノート・ストーリー | 動作中 | 投稿、ストーリー、マップストーリー |
| モーメント | 動作中 | 1日1回、みんな同時に「いまの瞬間」を撮る |
| ショート | 動作中 | 縦型の短い動画 |
| 動画 | 動作中 | アップロード、再生、プレイリスト、コメント |
| ライブ配信 | 動作中 | 配信、視聴、コメント・ギフト |
| たまり場（音声ルーム） | 動作中 | 集まって話せる音声ルーム |
| コミュニティ | 動作中 | 参加、スレッド、メンバー |
| あそぶ予定 | 動作中 | ひま、予定、日程調整、記念日 |
| 学校 | 動作中 | 時間割、勉強、テスト |
| 質問箱・ほめ投票 | 動作中 | 匿名の質問、投票 |
| ミッション・バッジ | 動作中 | ミッション、バッジ、レベル、ストリーク |
| スタンプ・絵文字 | 動作中 | スタンプのパック、カスタム絵文字 |
| コイン | 動作中 | ウォレット、ギフト |
| 検索・ニュース・通知 | 動作中 | 検索、ニュース、アクティビティ、プッシュ通知 |
| ミニアプリ | 開発中 | チャット・コミュニティに埋め込むサードパーティのアプリ（[#41](https://github.com/fa0311/better-tokuly/issues/41)、[`docs/miniapps.md`](docs/miniapps.md)） |
| 連合（ActivityPub） | 開発中 | Misskey / Mastodon とのフォロー・投稿・リアクション（[#16](https://github.com/fa0311/better-tokuly/issues/16)、[`docs/federation.md`](docs/federation.md)） |
| Tokuly Bot | 開発中 | グループに入る AI エージェントの Bot（[#92](https://github.com/fa0311/better-tokuly/issues/92)） |

## 構成

```
proto/       API の契約（Protobuf, Connect RPC）
backend/     Rust ワークスペース。ドメインごとに 1 クレート、バイナリは 1 つ
apps/web     Web アプリ（TanStack Start）
apps/mobile  iOS / Android アプリ（Expo）
apps/studio  配信スタジオ（Tauri）
packages/    アプリ間で共有する API クライアント・ロジック・文言
infra/       Docker Compose で使う設定とイメージ
docs/        機能の範囲、イベント、設定、デモ
```

## 動かす

```sh
tools/init-env.sh        # .env に秘密鍵を生成
docker compose up -d     # http://localhost
```

設定は [`docs/configuration.md`](docs/configuration.md)、4 GB と 8 GB のマシンでのメモリは [`docs/memory.md`](docs/memory.md)、ボットが動き回るデモは [`docs/demo.md`](docs/demo.md)、メトリクスとダッシュボードは [`docs/monitoring.md`](docs/monitoring.md)、アップデートとバックアップは [`docs/backup.md`](docs/backup.md)。

開発（インフラだけ起動して、サーバーと Web を手元で動かす）:

```sh
tools/dev/infra.sh install && tools/dev/infra.sh up && eval "$(tools/dev/infra.sh env)"
(cd backend && cargo run -p tokuly-server -- all)
pnpm install && pnpm proto:gen && pnpm dev:web          # http://localhost:3000
```

規約: [`backend/README.md`](backend/README.md) · [`apps/web/README.md`](apps/web/README.md) ·
[`apps/mobile/README.md`](apps/mobile/README.md) · [`packages/README.md`](packages/README.md) ·
機能の範囲は [`docs/domains.md`](docs/domains.md)。

## ライセンス

[MIT](LICENSE)。地名・境界データの出典は [`backend/crates/geo/data/README.md`](backend/crates/geo/data/README.md)。
配布する `backend` イメージには GPL-3.0-or-later の FFmpeg が別プログラムとして入っています（[`docs/third-party.md`](docs/third-party.md)）。

---

**English.** Tokuly is a super app built around a live map of your friends (in the spirit of Bump / Zenly):
location sharing, chat, notes, video, live streaming and shorts. A ground-up rebuild of the original Tokuly,
under heavy development. Run it with `tools/init-env.sh && docker compose up -d`. MIT; the published `backend`
image also carries a GPL-3.0-or-later FFmpeg binary.
