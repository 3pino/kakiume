// テーマ（システムに合わせる・ライト・ダーク）。disnans と同じ 3 択。
// 選んだテーマはこの WebView に保存する（ツールの画面と単語登録のウィンドウで共通）。
// 「システムに合わせる」のときは data-theme を付けず、design-system の prefers-color-scheme に任せる

export type ThemePref = 'system' | 'light' | 'dark';
export const THEME_CHOICES: readonly ThemePref[] = ['system', 'light', 'dark'];

const KEY = 'kakiume-tool.theme';

export function parseTheme(value: string | null): ThemePref {
  return THEME_CHOICES.find((choice) => choice === value) ?? 'system';
}

function stored(): ThemePref {
  try {
    return parseTheme(localStorage.getItem(KEY));
  } catch {
    return 'system';
  }
}

class Theme {
  pref = $state<ThemePref>(stored());

  set(pref: ThemePref): void {
    this.pref = pref;
    try {
      localStorage.setItem(KEY, pref);
    } catch {
      /* 保存できなくても、この起動の間は効く */
    }
    this.apply();
  }

  apply(): void {
    const root = document.documentElement;
    if (this.pref === 'system') root.removeAttribute('data-theme');
    else root.setAttribute('data-theme', this.pref);
  }
}

export const theme = new Theme();
