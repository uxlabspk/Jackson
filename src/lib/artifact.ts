import { create } from "zustand";

export type ArtifactKind = "mermaid" | "svg" | "html" | "code";

export interface Artifact {
  kind: ArtifactKind;
  code: string;
  lang?: string;
  title: string;
}

interface ArtifactState {
  current: Artifact | null;
  open: (a: Artifact) => void;
  close: () => void;
}

export const useArtifact = create<ArtifactState>((set) => ({
  current: null,
  open: (current) => set({ current }),
  close: () => set({ current: null }),
}));

export const KIND_LABEL: Record<ArtifactKind, string> = {
  mermaid: "Diagram",
  svg: "SVG",
  html: "HTML preview",
  code: "Code",
};

export const KIND_EXT: Record<ArtifactKind, string> = { mermaid: "mmd", svg: "svg", html: "html", code: "txt" };
