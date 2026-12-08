// The model and effort a session can be started with.
//
// Shared by the start dialog and the settings panel: a default can only be set
// for something the dialog actually offers, and the two drifting apart would
// leave a stored default the dialog cannot show.

import { t } from "./i18n";

export interface Choice {
  /** What the CLI takes; the empty string means "whatever it would pick". */
  value: string;
  label: string;
}

/** Aliases rather than pinned ids: `claude --model opus` follows the CLI's own
 *  idea of the current Opus, which is what someone picking "Opus" means. */
export const MODEL_CHOICES: Choice[] = [
  { value: "opus", label: "Opus" },
  { value: "sonnet", label: "Sonnet" },
  { value: "haiku", label: "Haiku" },
];

export const EFFORT_CHOICES: Choice[] = [
  { value: "low", label: t("effort.low") },
  { value: "medium", label: t("effort.medium") },
  { value: "high", label: t("effort.high") },
  { value: "xhigh", label: t("effort.xhigh") },
  { value: "max", label: t("effort.max") },
];
