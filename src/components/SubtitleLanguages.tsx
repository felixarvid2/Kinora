import { ArrowUp, X } from "lucide-react";
import { useMemo } from "react";
import { locale, t } from "@/i18n";
import { languageChoices, languageKey, languageName, uniqueLanguages } from "@/lib/languages";
import { IconButton, Select } from "./ui";

function pickerOrder(code: string) {
  return code === "en" ? 0 : code === "sv" ? 1 : 2;
}

export function useLanguageOptions() {
  const language = locale();
  return useMemo(() => {
    const collator = new Intl.Collator(language);
    return languageChoices.map((value) => ({ value, label: languageName(value) }))
      .sort((a, b) => pickerOrder(a.value) - pickerOrder(b.value) || collator.compare(a.label, b.label));
  }, [language]);
}

export function SubtitleLanguages({ values, onChange }: { values: string[]; onChange: (languages: string[]) => void }) {
  const options = useLanguageOptions();
  const choices = uniqueLanguages(values);
  const selected = new Set(choices.map(languageKey));
  return (
    <div className="flex w-64 max-w-full flex-col gap-2">
      {choices.map((code, index) => {
        const name = languageName(code);
        return (
          <div className="flex items-center gap-1 rounded-lg bg-surface-2 pl-3 text-sm" key={code + index}>
            <span className="text-muted">{index + 1}.</span>
            <span className="flex-1 truncate">{name}</span>
            <IconButton icon={ArrowUp} disabled={index === 0} label={t("Move {language} up", { language: name })}
              onClick={() => {
                const next = [...choices];
                next.splice(index, 1);
                next.splice(index - 1, 0, code);
                onChange(next);
              }} />
            <IconButton icon={X} label={t("Remove {language}", { language: name })}
              onClick={() => onChange(choices.filter((_, i) => i !== index))} />
          </div>
        );
      })}
      <Select label={t("Preferred subtitle languages")} value=""
        options={[{ value: "", label: t("Add language…") }, ...options.filter((o) => !selected.has(o.value))]}
        onChange={(code) => { if (code) onChange([...choices, code]); }} />
    </div>
  );
}
