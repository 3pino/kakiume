/** 絞り込みの文字を、どれかの文字列が含んでいるか（空なら全部） */
export function matches(filter: string, texts: readonly string[]): boolean {
  return filter === '' || texts.some((text) => text.includes(filter));
}
