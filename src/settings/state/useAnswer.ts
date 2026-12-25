import { useEffect, useState } from "react";

/** What a failed question gives in place of an answer; undefined: the last answer stays.
 *  `again`: asked by the window, after the one when it opened. */
type OnError<T> = (error: unknown, again: boolean) => T | null | undefined;

/**
 * What a command of the app answers, asked when the window opens and again with the second
 * value. Null: not answered yet, or it failed (`onError` may give something else).
 */
export function useAnswer<T>(command: () => Promise<T>, onError: OnError<T> = () => null) {
  const [answer, setAnswer] = useState<T | null>(null);
  const ask = (again: boolean) => {
    void command().then(setAnswer, (error) => {
      const instead = onError(error, again);
      if (instead !== undefined) setAnswer(instead);
    });
  };
  useEffect(() => ask(false), []);
  return [answer, () => ask(true)] as const;
}
