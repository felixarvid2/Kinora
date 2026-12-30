import type { AppSettings } from "@/types/api";
import { msg } from "@/i18n";

export const homeLabels = {
  featured: msg("Featured"),
  continue_watching: msg("Continue watching"),
  next_up: msg("Next up"),
  following: msg("New from followed shows"),
  profile_queue: msg("Profile queue"),
  my_list: msg("My list"),
  trending: msg("Popular now"),
  recommendations: msg("Recommended for you"),
  recently_added_movies: msg("Recently added movies"),
  recently_added_shows: msg("Recently added shows"),
  recently_added: msg("Saved streams"),
  favorites: msg("Favourites"),
  recently_watched: msg("Recently played"),
};
export type HomeSection = keyof typeof homeLabels;
type Interface = AppSettings["interface"];
const keys = Object.keys(homeLabels) as HomeSection[];
const known = (key: string): key is HomeSection => Object.hasOwn(homeLabels, key);

export function homeLayout(settings: Pick<Interface, "home_sections" | "home_order">) {
  const order = [...new Set([...(settings.home_order ?? []).filter(known), ...keys])];
  const visible = new Set(settings.home_sections.filter(known));
  // These rows used to share one switch. Keep viewing history private when
  // someone had hidden it before the upgrade. An empty layout stays empty.
  if (!settings.home_order?.length && visible.size) {
    if (visible.has("continue_watching")) {
      visible.add("featured");
      visible.add("next_up");
      visible.add("profile_queue");
    }
    if (visible.has("recently_watched")) visible.add("recommendations");
    if (visible.has("recently_added")) visible.add("my_list");
    visible.add("trending");
    visible.add("following");
  }
  return { order, visible };
}

export function changeHomeSection(settings: Interface, key: HomeSection, action: "up" | "down" | boolean) {
  const { order, visible } = homeLayout(settings);
  if (typeof action === "boolean") {
    if (action) visible.add(key);
    else visible.delete(key);
  } else {
    const index = order.indexOf(key);
    const target = index + (action === "up" ? -1 : 1);
    if (!order[target]) return;
    order.splice(index, 1);
    order.splice(target, 0, key);
  }
  settings.home_order = [...order, ...(settings.home_order ?? []).filter(id => !known(id))];
  settings.home_sections = [...order.filter(id => visible.has(id)), ...settings.home_sections.filter(id => !known(id))];
}
