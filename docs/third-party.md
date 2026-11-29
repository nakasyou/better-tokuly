# 同梱しているサードパーティのソフトウェア

配布している `backend` イメージには、動画の変換に使う FFmpeg（[wader/static-ffmpeg](https://github.com/wader/static-ffmpeg)
のビルド、x264 / x265 入り）が別プログラムとして入っています。この FFmpeg は GPL-3.0-or-later です。
Tokuly 自身のコードは MIT のままですが、イメージを再配布するときは FFmpeg 部分に GPL の条件
（ライセンス文の同梱とソースコードの入手方法の案内。ソースは上記リポジトリと
[ffmpeg.org](https://ffmpeg.org/download.html) にあります）が付いてきます。

サーバー（`tokuly` バイナリと `backend` イメージ）に入っている Rust のクレートは、それぞれの名前・版・ライセンスと
ソースの入手先を `THIRD-PARTY-NOTICES.html` にまとめています。リリースのアーカイブ（サーバーのバイナリとセルフホスト用キット）
とイメージの `/usr/share/doc/tokuly/` に入っていて、[cargo-about](https://github.com/EmbarkStudios/cargo-about) が
`backend/Cargo.lock` から生成します（`tools/ci/third-party-notices.sh`）。MPL-2.0 のクレート（servo-webvtt、
webauthn-rs、cssparser など）は改変せずに使っていて、ソースは一覧にある crates.io の各ページから入手できます。

時間帯の境界（`tokuly-geo` が `tzf-dist` として組み込み）は
[timezone-boundary-builder](https://github.com/evansiroky/timezone-boundary-builder) のデータで、
© OpenStreetMap contributors、[ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/) です。

`monitoring` プロファイルの Grafana に入れている PostgreSQL・Valkey・NATS のダッシュボードは、それぞれの
エクスポーターのプロジェクトのもの（Apache-2.0 または MIT）です。出典とライセンスは
[`infra/grafana/dashboards/Infrastructure/NOTICE.md`](../infra/grafana/dashboards/Infrastructure/NOTICE.md) にあります。
