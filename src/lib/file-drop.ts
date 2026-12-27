import { useEffect, useRef, useState } from "react";

const IMAGE_NAME = /\.(png|jpe?g|webp)$/i;
const ZIP_NAME = /\.zip$/i;

/** What the player is holding over the window. Names are only known after dropping. */
export type DragKind = "image" | "zip" | "other";

export interface DroppedFiles {
  images: File[];
  zips: File[];
  others: File[];
}

function hasFiles(data: DataTransfer): boolean {
  return Array.from(data.types).includes("Files");
}

function kindOf(data: DataTransfer): DragKind {
  const types = Array.from(data.items, (item) => item.type);
  if (types.some((type) => type.startsWith("image/"))) return "image";
  return types.some((type) => type.includes("zip")) ? "zip" : "other";
}

export function sortFiles(files: File[]): DroppedFiles {
  const sorted: DroppedFiles = { images: [], zips: [], others: [] };
  for (const file of files) {
    if (file.type.startsWith("image/") || IMAGE_NAME.test(file.name)) sorted.images.push(file);
    else if (ZIP_NAME.test(file.name)) sorted.zips.push(file);
    else sorted.others.push(file);
  }
  return sorted;
}

/**
 * Takes files dropped anywhere in the window. Text and links dragged inside the launcher are not
 * files, so they never reach `onDrop`. Returns what is being dragged right now.
 */
export function useFileDrop(onDrop: (files: DroppedFiles) => void): DragKind | null {
  const [drag, setDrag] = useState<DragKind | null>(null);
  const handler = useRef(onDrop);
  handler.current = onDrop;

  useEffect(() => {
    let timer = 0;
    const end = () => {
      window.clearTimeout(timer);
      setDrag(null);
    };
    const onDragOver = (e: DragEvent) => {
      // Always handled here: the webview would otherwise open the file in place of the launcher.
      e.preventDefault();
      if (!e.dataTransfer) return;
      if (!hasFiles(e.dataTransfer)) {
        e.dataTransfer.dropEffect = "none";
        return;
      }
      e.dataTransfer.dropEffect = "copy";
      setDrag(kindOf(e.dataTransfer));
      // Leaving the window is not reported reliably, but these events stop at once.
      window.clearTimeout(timer);
      timer = window.setTimeout(end, 400);
    };
    const onFiles = (e: DragEvent) => {
      e.preventDefault();
      end();
      if (!e.dataTransfer || !hasFiles(e.dataTransfer)) return;
      const files = Array.from(e.dataTransfer.files);
      if (files.length > 0) handler.current(sortFiles(files));
    };
    window.addEventListener("dragover", onDragOver);
    window.addEventListener("drop", onFiles);
    return () => {
      end();
      window.removeEventListener("dragover", onDragOver);
      window.removeEventListener("drop", onFiles);
    };
  }, []);

  return drag;
}
