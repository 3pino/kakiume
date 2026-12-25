import { osName } from '@3pino/app-kit-web/core/platform';
import { api, errorText } from './api';
import { dismissImeStale } from './imeStale';

/**
 * 動いている IME に設定を読み直させ、結果の通知文を返す。
 * 自動で反映できたときは完了メッセージのみ返し、ユーザー側の操作や対処が必要なときだけ理由を添える。
 */
export async function reloadImeNotice(done: string): Promise<string> {
  try {
    if ((await api.reloadIme()) === 'done') {
      dismissImeStale();
      return done;
    }
    return osName() === 'windows'
      ? `${done}（入力先のアプリを再起動すると反映されます）`
      : `${done}（反映するには fcitx5 を再起動してください）`;
  } catch (e) {
    return `${done}（fcitx5 の再起動に失敗しました: ${errorText(e)}）`;
  }
}
