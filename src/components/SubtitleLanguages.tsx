import { ArrowUp, X } from "lucide-react";
import { useMemo } from "react";
import { locale, t } from "@/i18n";
import { languageName } from "@/lib/format";
import { IconButton, Select } from "./ui";

// ISO 639-1. Keep previously saved three-letter and regional preferences intact.
const codes = (
  "aa ab ae af ak am an ar as av ay az ba be bg bh bi bm bn bo br bs ca ce ch co cr cs cu cv cy " +
  "da de dv dz ee el en eo es et eu fa ff fi fj fo fr fy ga gd gl gn gu gv ha he hi ho hr ht hu hy hz " +
  "ia id ie ig ii ik io is it iu ja jv ka kg ki kj kk kl km kn ko kr ks ku kv kw ky la lb lg li ln lo lt lu lv " +
  "mg mh mi mk ml mn mr ms mt my na nb nd ne ng nl nn no nr nv ny oc oj om or os pa pi pl ps pt qu rm rn ro ru rw " +
  "sa sc sd se sg si sk sl sm sn so sq sr ss st su sv sw ta te tg th ti tk tl tn to tr ts tt tw ty ug uk ur uz " +
  "ve vi vo wa wo xh yi yo za zh zu pt-BR zh-Hans zh-Hant"
).split(" ");

export function SubtitleLanguages({ values, onChange }: { values: string[]; onChange: (languages: string[]) => void }) {
  const language = locale();
  const options = useMemo(() => {
    const collator = new Intl.Collator(language);
    return codes.map((value) => ({ value, label: languageName(value) }))
      .sort((a, b) => collator.compare(a.label, b.label));
  }, [language]);
  const selected = new Set(values.map((code) => languageName(code)));
  return (
    <div className="flex w-64 max-w-full flex-col gap-2">
      {values.map((code, index) => {
        const name = languageName(code);
        return (
          <div className="flex items-center gap-1 rounded-lg bg-surface-2 pl-3 text-sm" key={code + index}>
            <span className="text-muted">{index + 1}.</span>
            <span className="flex-1 truncate">{name}</span>
            <IconButton icon={ArrowUp} disabled={index === 0} label={t("Move {language} up", { language: name })}
              onClick={() => {
                const next = [...values];
                next.splice(index, 1);
                next.splice(index - 1, 0, code);
                onChange(next);
              }} />
            <IconButton icon={X} label={t("Remove {language}", { language: name })}
              onClick={() => onChange(values.filter((_, i) => i !== index))} />
          </div>
        );
      })}
      <Select label={t("Preferred subtitle languages")} value=""
        options={[{ value: "", label: t("Add language…") }, ...options.filter((o) => !selected.has(o.label))]}
        onChange={(code) => { if (code) onChange([...values, code]); }} />
    </div>
  );
}
