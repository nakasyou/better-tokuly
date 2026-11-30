/** The desktop studio's own screens. What it shares with the web's studio is in `live`. */
export default {
  appName: "Tokuly Studio",
  signIn: {
    title: "デスクトップから配信しよう！",
    lead: "コメントを見ながら、OBS と並べて配信を回せるスタジオです。まずは Tokuly アカウントでログインしてね。",
    start: "ブラウザでログイン",
    starting: "準備中…",
    codeTitle: "ブラウザでこのコードを承認してね",
    codeLead:
      "ブラウザが開いて、Tokuly の承認ページが出ます。同じコードが表示されていたら「承認する」を押してね。",
    codeLabel: "確認コード",
    openAgain: "ブラウザをもう一度ひらく",
    copyLink: "リンクをコピー",
    linkCopied: "リンクをコピーしました！",
    waiting: "承認を待っています…",
    expiresIn: "あと{{minutes}}分で期限切れ",
    cancel: "やめる",
    denied: "ログインが拒否されました。自分で始めたログインなら、もう一度ためしてね。",
    expired: "コードの期限が切れました。もう一度はじめてね。",
    failed: "ログインできませんでした。ネットワークを確認して、もう一度ためしてね。",
    notRemembered:
      "このパソコンの鍵束（キーチェーン）が使えないので、次に起動したときはもう一度ログインしてね。",
    safety: "コードは他の人に教えないでね。ログインに使うのはあなたのブラウザだけです。",
  },
  server: {
    title: "どのサーバーにつなぐ？",
    lead: "Tokuly はだれでもサーバーを立てられます。使っているサーバーのアドレスを入れてね（例: tokuly.example）。",
    label: "サーバーのアドレス",
    submit: "このサーバーにつなぐ",
    checking: "サーバーを確認中…",
    change: "サーバーを変える",
    back: "もどる",
    invalid:
      "アドレスの形がちがうみたい。tokuly.example や https://tokuly.example のように入れてね。",
    insecure: "https のサーバーにだけつなげます。アドレスが https:// ではじまるか確認してね。",
    unreachable:
      "サーバーにつながりませんでした。アドレスが Tokuly のサーバーのものか、ネットワークがつながっているか確認してね。",
    notTokuly: "ここは Tokuly のサーバーではないみたい。アドレスを確認してね。",
    notKept: "サーバーを保存できませんでした。アプリを再起動して、もう一度ためしてね。",
  },
  views: {
    label: "表示の切り替え",
  },
  overlays: {
    urlHidden: "（伏せています。表示を押すと見えます）",
    previewLead:
      "保存すると、OBS に映るのと同じ表示がここに出ます。テストアラートもここで確かめられます。",
    previewElsewhere:
      "このウィジェットの URL は、選んだサーバーとは別の場所を指しています。安全のため、ここには映しません！",
  },
  account: {
    signOut: "ログアウト",
    signedInAs: "{{name}} でログイン中",
  },
  streams: {
    title: "配信",
    empty: "まだ配信はありません。「配信を作る」からはじめよう！",
    noChannelTitle: "まずはチャンネルを作ろう！",
    noChannelBody: "ライブ配信はチャンネルから行います。Web 版で30秒で作れるよ。",
    openWeb: "Web で作る",
    reload: "もう一度読みこむ",
    pick: "左の一覧から配信をえらんでね",
    pickLead: "配信をえらぶと、配信キー・チャット・いまの様子がここに出ます。",
  },
  create: {
    title: "配信を作る",
    titleLabel: "タイトル",
    schedule: "日時を決めて予約する",
    when: "開始日時",
    submit: "配信を作る",
    submitScheduled: "配信を予約する",
  },
  edit: {
    audienceOnWeb: "公開範囲（サークル・親しい友達）は Web 版で変えられます。",
  },
  publish: {
    methodLead: "このアプリからそのまま配信するか、OBSなどの配信ソフトを使うかえらべます。",
    app: "このアプリで配信",
    denied: "カメラとマイクの使用が許可されていません。パソコンの設定（プライバシー）を確認してね",
    unsupported: "この環境ではアプリから配信できません。OBSなどの配信ソフトを使ってね",
    keepOpen:
      "このウィンドウを開いたままにしてね。ほかの配信に切り替えたり閉じたりすると、送信は止まります。",
  },
  stream: {
    goLive: "配信スタート",
    end: "配信を終了",
    endConfirm: "配信を終了しますか？視聴者に終了が伝わり、同じ配信は再開できません。",
    cancel: "配信をとりやめる",
    cancelConfirm: "この配信をとりやめますか？配信予定から消えます。",
    openPage: "視聴ページをブラウザでひらく",
  },
  stats: {
    label: "いまの様子",
    viewers: "視聴中",
    peak: "最大同接",
    likes: "いいね",
    gifts: "ギフト",
    giftCoins: "{{formatted}} コイン",
    uptime: "配信時間",
  },
  chat: {
    slowMode: "低速モード",
    unpin: "固定をはずす",
    unpinned: "固定をはずしました",
  },
  confirm: {
    yes: "はい",
    no: "やめておく",
  },
} as const;
