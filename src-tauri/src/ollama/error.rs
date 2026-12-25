//! Why the local AI gave no answer that can be used.

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OllamaError {
    /// The endpoint is not a loopback http:// address.
    NotLocal,
    /// Nothing answers: Ollama is not installed or not running.
    Unreachable,
    Timeout,
    /// Ollama answered with an error, for example an unknown model name.
    Rejected,
    BadResponse,
    Empty,
    /// Punctuation only: the answer changed characters, so it was not used.
    Changed,
}

impl OllamaError {
    /// Shown briefly on screen after the faithful transcript was used instead.
    pub fn notice(self) -> &'static str {
        match self {
            Self::NotLocal => "整形の接続先がこのPCではないため、元の文を入力しました",
            Self::Unreachable => "整形用のAI（Ollama）に接続できないため、元の文を入力しました",
            Self::Timeout => "整形に時間がかかりすぎたため、元の文を入力しました",
            Self::Rejected => "整形用のAIがモデルを使えないため、元の文を入力しました",
            Self::BadResponse | Self::Empty | Self::Changed => {
                "整形の結果を受け取れなかったため、元の文を入力しました"
            }
        }
    }

    /// Plain explanation for the settings screen.
    pub fn status(self) -> &'static str {
        match self {
            Self::NotLocal => "接続先はこのPC（127.0.0.1 または localhost）にしてください",
            Self::Unreachable => "Ollama に接続できません。Ollama が起動しているか確認してください",
            Self::Timeout => "Ollama の応答がありません",
            Self::Rejected => "Ollama がエラーを返しました",
            Self::BadResponse | Self::Empty | Self::Changed => "Ollama の応答を読み取れません",
        }
    }
}
