import { useEffect, useState, type FormEvent } from "react";
import { Link } from "react-router";
import { Check, LoaderCircle, Pencil, Plus, RefreshCw, Sparkles, Trash2 } from "lucide-react";
import { Button, Card, TextInput } from "@/components/ui";
import { t, tn } from "@/i18n";
import {
  deleteCustomSource,
  fetchAddonManifest,
  fetchCustomSources,
  previewCustomSource,
  saveCustomSource,
  storedAddonUrl,
  type CustomSource,
  type CustomSourceInput,
  type CustomSourcePreview,
} from "@/services/openStreams";
import { activateStreamPlugin, deactivateStreamPlugin, loadStreamPlugin } from "@/services/streamPlugin";
import { toast } from "@/stores/toasts";

function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

interface PageForm {
  name: string;
  url: string;
  itemSelector: string;
  titleSelector: string;
  linkSelector: string;
  posterSelector: string;
  descriptionSelector: string;
  yearSelector: string;
  streamSelector: string;
  streamRegex: string;
}

const EMPTY_PAGE_FORM: PageForm = {
  name: "",
  url: "",
  itemSelector: "",
  titleSelector: "",
  linkSelector: "",
  posterSelector: "",
  descriptionSelector: "",
  yearSelector: "",
  streamSelector: "",
  streamRegex: "",
};

function formFromSource(source: CustomSource): PageForm {
  return {
    name: source.name,
    url: source.url,
    itemSelector: source.itemSelector ?? "",
    titleSelector: source.titleSelector ?? "",
    linkSelector: source.linkSelector ?? "",
    posterSelector: source.posterSelector ?? "",
    descriptionSelector: source.descriptionSelector ?? "",
    yearSelector: source.yearSelector ?? "",
    streamSelector: source.streamSelector ?? "",
    streamRegex: source.streamRegex ?? "",
  };
}

function formInput(form: PageForm): CustomSourceInput {
  return {
    type: "movie",
    name: form.name,
    url: form.url,
    itemSelector: form.itemSelector,
    titleSelector: form.titleSelector,
    linkSelector: form.linkSelector,
    posterSelector: form.posterSelector,
    descriptionSelector: form.descriptionSelector,
    yearSelector: form.yearSelector,
    streamSelector: form.streamSelector,
    streamRegex: form.streamRegex,
  };
}

/** Settings can open before Streams. Use the same provider and profile storage. */
export function CustomPages() {
  const [baseUrl, setBaseUrl] = useState("");
  const [sources, setSources] = useState<CustomSource[]>([]);
  const [attempt, setAttempt] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [form, setForm] = useState<PageForm>(EMPTY_PAGE_FORM);
  const [busy, setBusy] = useState<"test" | "save" | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [preview, setPreview] = useState<CustomSourcePreview | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    let activated = false;
    setError(null);
    void (async () => {
      const plugin = await loadStreamPlugin();
      if (signal.aborted) return;
      const address = plugin ? activateStreamPlugin(plugin) : storedAddonUrl();
      activated = !!plugin;
      const manifest = await fetchAddonManifest(address, signal);
      if (signal.aborted) return;
      if (manifest.id !== "org.kinora.open-streams") {
        setError(t("Connect to Open Streams to manage pages."));
        return;
      }
      const pages = await fetchCustomSources(address, signal);
      if (signal.aborted) return;
      setSources(pages);
      setBaseUrl(address);
    })().catch((e) => {
      if (!signal.aborted) setError(t("Could not read the saved pages: {error}", { error: errorText(e) }));
    });
    return () => {
      controller.abort();
      if (activated) deactivateStreamPlugin();
    };
  }, [attempt]);

  const openAdd = () => {
    setEditingId(null);
    setForm(EMPTY_PAGE_FORM);
    setFormError(null);
    setPreview(null);
    setFormOpen(true);
  };

  const openEdit = (source: CustomSource) => {
    setEditingId(source.id);
    setForm(formFromSource(source));
    setFormError(null);
    setPreview(null);
    setFormOpen(true);
  };

  const closeForm = () => {
    setFormOpen(false);
    setEditingId(null);
    setPreview(null);
    setFormError(null);
  };

  const setField = (key: keyof PageForm, value: string) => setForm((previous) => ({ ...previous, [key]: value }));

  const testPage = async () => {
    setBusy("test");
    setFormError(null);
    setPreview(null);
    try {
      setPreview(await previewCustomSource(baseUrl, formInput(form)));
    } catch (e) {
      setFormError(errorText(e));
    } finally {
      setBusy(null);
    }
  };

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy("save");
    setFormError(null);
    try {
      const saved = await saveCustomSource(baseUrl, formInput(form), editingId ?? undefined);
      setSources((previous) => (editingId ? previous.map((s) => (s.id === saved.id ? saved : s)) : [...previous, saved]));
      toast.success(editingId ? t("Saved {name}", { name: saved.name }) : t("{name} added", { name: saved.name }));
      closeForm();
    } catch (err) {
      setFormError(errorText(err));
    } finally {
      setBusy(null);
    }
  };

  const remove = async (source: CustomSource) => {
    setDeleting(source.id);
    try {
      await deleteCustomSource(baseUrl, source.id);
      setSources((previous) => previous.filter((s) => s.id !== source.id));
      toast.success(t("{name} removed", { name: source.name }));
    } catch (err) {
      toast.error(errorText(err));
    } finally {
      setDeleting(null);
    }
  };

  const field = (label: string, key: keyof PageForm, placeholder: string, help?: string) => (
    <label className="block min-w-0">
      <span className="mb-1 block text-xs font-medium text-muted">{label}</span>
      <TextInput
        aria-label={label}
        value={form[key]}
        onChange={(e) => setField(key, e.target.value)}
        placeholder={placeholder}
        className="h-9 w-full font-mono text-xs"
        spellCheck={false}
      />
      {help && <span className="mt-1 block text-[11px] leading-relaxed text-faint">{help}</span>}
    </label>
  );

  return (
    <Card className="mb-7">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-accent-soft text-accent">
              <Sparkles size={15} aria-hidden />
            </span>
            <h2 className="text-sm font-semibold">{t("Pages you add")}</h2>
          </div>
          <p className="mt-1.5 max-w-2xl text-xs leading-relaxed text-muted">
            {t("Point the add-on at a page you have the right to use and choose what to pick from it. Each page becomes its own catalog under Streams.")}
          </p>
        </div>
        {baseUrl && !formOpen && (
          <Button variant="secondary" icon={Plus} onClick={openAdd} disabled={deleting !== null}>
            {t("Add page")}
          </Button>
        )}
      </div>

      {!baseUrl && error === null && (
        <div className="mt-3 flex items-center gap-2 text-xs text-muted" role="status">
          <LoaderCircle size={14} className="animate-spin text-accent" aria-hidden />
          {t("Looking for saved pages…")}
        </div>
      )}
      {error !== null && (
        <div className="mt-4 space-y-2">
          <p role="alert" className="break-words text-sm text-muted">{error}</p>
          <div className="flex items-center gap-4">
            <Button icon={RefreshCw} onClick={() => setAttempt((n) => n + 1)}>{t("Try again")}</Button>
            <Link to="/streams" className="text-sm text-accent">{t("Streams")}</Link>
          </div>
        </div>
      )}

      {sources.length > 0 && !formOpen && (
        <ul className="mt-4 space-y-2">
          {sources.map((source) => (
            <li
              key={source.id}
              className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-line bg-surface-2/40 px-3 py-2"
            >
              <div className="min-w-0">
                <div className="truncate text-sm font-medium">{source.name}</div>
                <div className="truncate font-mono text-xs text-faint">{source.url}</div>
              </div>
              <div className="flex shrink-0 gap-1">
                <Button variant="ghost" icon={Pencil} disabled={deleting !== null} onClick={() => openEdit(source)}>
                  {t("Edit")}
                </Button>
                <Button
                  variant="ghost"
                  icon={deleting === source.id ? LoaderCircle : Trash2}
                  disabled={deleting !== null}
                  onClick={() => void remove(source)}
                >
                  {t("Delete")}
                </Button>
              </div>
            </li>
          ))}
        </ul>
      )}

      {formOpen && (
        <form onSubmit={(e) => void save(e)} className="mt-5 border-t border-line pt-5">
          <h3 className="text-sm font-semibold">{editingId ? t("Edit page") : t("Add a page to scrape")}</h3>
          <p className="mt-1 text-xs leading-relaxed text-muted">
            {t("Selectors are CSS selectors, like article.film or a[href$='.mp4']. Leave a field empty to let the add-on try common patterns.")}
          </p>
          <div className="mt-4 grid gap-3 sm:grid-cols-2">
            {field(t("Page name"), "name", "My open films")}
            {field(t("Page address"), "url", "https://example.org/films", t("Use {search} and {page} in the address if the site has them."))}
            {field(t("Item selector"), "itemSelector", "article.film", t("CSS selector for each film. Leave empty when the page is one film."))}
            {field(t("Title selector"), "titleSelector", "h2 a")}
            {field(t("Link selector"), "linkSelector", "h2 a", t("Leave empty to use the first link in each item."))}
            {field(t("Poster selector"), "posterSelector", "img")}
            {field(t("Description selector"), "descriptionSelector", "p.summary")}
            {field(t("Year selector"), "yearSelector", ".year")}
            {field(t("Video link selector"), "streamSelector", "video source, a[href$='.mp4']", t("Leave both video fields empty to find common video links automatically."))}
            {field(t("Video link regex"), "streamRegex", "https?://[^\"']+\\.mp4")}
          </div>

          <div className="mt-4 flex flex-wrap items-center gap-2">
            <Button
              variant="primary"
              type="submit"
              icon={busy === "save" ? LoaderCircle : Check}
              disabled={busy !== null}
            >
              {busy === "save" ? t("Saving…") : t("Save page")}
            </Button>
            <Button
              variant="secondary"
              icon={busy === "test" ? LoaderCircle : RefreshCw}
              disabled={busy !== null}
              onClick={() => void testPage()}
            >
              {busy === "test" ? t("Testing…") : t("Test page")}
            </Button>
            <Button variant="ghost" onClick={closeForm} disabled={busy !== null}>
              {t("Cancel")}
            </Button>
          </div>

          {formError && (
            <p className="mt-3 text-xs leading-relaxed text-danger" role="alert">
              {formError}
            </p>
          )}

          {preview && (
            <div className="mt-4 rounded-xl border border-line bg-surface-2/50 p-3 text-xs" role="status">
              <div className="font-medium">
                {tn(preview.items.length, "Found 1 film", "Found {n} films")}
              </div>
              {preview.items.length > 0 && (
                <p className="mt-1 text-muted">{preview.items.map((item) => item.name).join(" · ")}</p>
              )}
              {preview.items.length > 0 &&
                (preview.streamError ? (
                  <p className="mt-2 text-danger">
                    {t("Video links could not be checked: {error}", { error: preview.streamError })}
                  </p>
                ) : preview.streams.length > 0 ? (
                  <p className="mt-2 text-muted">
                    {tn(preview.streams.length, "Found 1 video link: {names}", "Found {n} video links: {names}", {
                      names: preview.streams.map((stream) => stream.filename).join(", "),
                    })}
                  </p>
                ) : (
                  <p className="mt-2 text-danger">
                    {t("No video links found. Check the video selectors or regex.")}
                  </p>
                ))}
              {preview.items.length === 0 && (
                <p className="mt-1 text-muted">{t("No films matched. Check the page address and the item selector.")}</p>
              )}
            </div>
          )}
        </form>
      )}
    </Card>
  );
}
