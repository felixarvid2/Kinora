export const profileId = (window as Window & { __KINORA_PROFILE__?: string }).__KINORA_PROFILE__ ?? "";
export const profileKey = (name: string) => profileId ? profileId + "." + name : name;
