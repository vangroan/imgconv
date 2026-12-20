"""Tkinter graphical interface."""

import shutil
import tempfile
import tkinter as tk
from pathlib import Path
from tkinter import filedialog, messagebox, ttk

from PIL import Image, ImageTk, UnidentifiedImageError
from tkinterdnd2 import DND_FILES, TkinterDnD

from imgconv.convert import Format, convert, load_image, target_formats

PROMPT = "Drop an image file here\nor click Open…"


def _format_size(num_bytes: int) -> str:
    size = float(num_bytes)
    for unit in ("B", "KB", "MB"):
        if size < 1024:
            return f"{size:.0f} {unit}" if unit == "B" else f"{size:.1f} {unit}"
        size /= 1024
    return f"{size:.1f} GB"


class App(ttk.Frame):  # pragma: no cover - needs a display; not run in CI
    def __init__(self, master: TkinterDnD.Tk, workdir: Path) -> None:
        super().__init__(master, padding=12)
        self.root = master
        self.workdir = workdir
        self.source: Path | None = None
        self.image: Image.Image | None = None
        self.formats: dict[str, Format] = {}
        self.converted: Path | None = None
        self.converted_format: Format | None = None
        self._photo: ImageTk.PhotoImage | None = None
        self._resize_job: str | None = None

        master.title("imgconv")
        master.minsize(420, 360)
        master.geometry("640x520")
        master.columnconfigure(0, weight=1)
        master.rowconfigure(0, weight=1)
        self.grid(sticky="nsew")
        self.columnconfigure(0, weight=1)
        self.rowconfigure(0, weight=1)

        # Preview area. Propagation is off so the image never resizes the window;
        # instead the image is scaled to fit whatever space the area is given.
        self.preview_area = ttk.Frame(self, relief="groove", borderwidth=2)
        self.preview_area.grid(row=0, column=0, sticky="nsew")
        self.preview_area.grid_propagate(False)
        self.preview_area.columnconfigure(0, weight=1)
        self.preview_area.rowconfigure(0, weight=1)
        self.preview = ttk.Label(self.preview_area, text=PROMPT, anchor="center", justify="center")
        self.preview.grid(sticky="nsew")
        self.preview_area.bind("<Configure>", self._on_preview_resize)

        self.info_label = ttk.Label(self, text="No image loaded")
        self.info_label.grid(row=1, column=0, sticky="w", pady=(8, 0))

        controls = ttk.Frame(self)
        controls.grid(row=2, column=0, sticky="ew", pady=(8, 0))
        controls.columnconfigure(2, weight=1)
        ttk.Button(controls, text="Open…", command=self._browse).grid(row=0, column=0)
        ttk.Label(controls, text="Convert to:").grid(row=0, column=1, padx=(12, 4))
        self.format_var = tk.StringVar()
        self.format_box = ttk.Combobox(
            controls, textvariable=self.format_var, state="disabled", width=16
        )
        self.format_box.grid(row=0, column=2, sticky="ew")
        self.format_box.bind("<<ComboboxSelected>>", self._on_format_change)
        self.convert_button = ttk.Button(
            controls, text="Convert", command=self._convert, state="disabled"
        )
        self.convert_button.grid(row=0, column=3, padx=(8, 0))
        self.save_button = ttk.Button(controls, text="Save…", command=self._save, state="disabled")
        self.save_button.grid(row=0, column=4, padx=(8, 0))

        self.status = ttk.Label(self, text="", foreground="gray")
        self.status.grid(row=3, column=0, sticky="w", pady=(8, 0))

        # Accept files dropped anywhere on the window.
        master.drop_target_register(DND_FILES)
        master.dnd_bind("<<Drop>>", self._on_drop)

    # --- loading -----------------------------------------------------------------

    def _on_drop(self, event: TkinterDnD.DnDEvent) -> str:
        paths = self.root.tk.splitlist(getattr(event, "data", ""))
        if paths:
            self.load(Path(paths[0]))
        return getattr(event, "action", "copy")

    def _browse(self) -> None:
        filename = filedialog.askopenfilename(
            parent=self.root,
            title="Open image",
            filetypes=[("Image files", "*.*")],
        )
        if filename:
            self.load(Path(filename))

    def load(self, path: Path) -> None:
        try:
            image = load_image(path)
        except (OSError, UnidentifiedImageError, Image.DecompressionBombError) as exc:
            messagebox.showerror("Cannot open image", f"{path.name}\n\n{exc}", parent=self.root)
            return

        self.source = path
        self.image = image
        self._discard_converted()

        self.formats = {f.label: f for f in target_formats(image.format)}
        labels = list(self.formats)
        self.format_box.configure(values=labels, state="readonly" if labels else "disabled")
        self.format_var.set(labels[0] if labels else "")
        self.convert_button.configure(state="normal" if labels else "disabled")

        width, height = image.size
        self.info_label.configure(
            text=f"{path.name}  —  {image.format or 'unknown'}, {width} x {height}, {image.mode}"
        )
        self.status.configure(text="")
        self._render_preview()

    # --- preview -----------------------------------------------------------------

    def _on_preview_resize(self, _event: tk.Event) -> None:
        # Debounce: re-scaling on every intermediate size while dragging is wasteful.
        if self._resize_job is not None:
            self.after_cancel(self._resize_job)
        self._resize_job = self.after(100, self._render_preview)

    def _render_preview(self) -> None:
        self._resize_job = None
        if self.image is None:
            return
        pad = 8
        box = (
            max(self.preview_area.winfo_width() - 2 * pad, 1),
            max(self.preview_area.winfo_height() - 2 * pad, 1),
        )
        thumb = self.image.copy()
        if thumb.mode not in ("RGB", "RGBA", "L", "LA"):
            thumb = thumb.convert("RGBA")
        thumb.thumbnail(box, Image.Resampling.LANCZOS)
        self._photo = ImageTk.PhotoImage(thumb)
        self.preview.configure(image=self._photo, text="")

    # --- converting and saving ----------------------------------------------------

    def _on_format_change(self, _event: tk.Event) -> None:
        self._discard_converted()
        self.status.configure(text="")

    def _discard_converted(self) -> None:
        if self.converted is not None:
            self.converted.unlink(missing_ok=True)
        self.converted = None
        self.converted_format = None
        self.save_button.configure(state="disabled")

    def _convert(self) -> None:
        fmt = self.formats.get(self.format_var.get())
        if self.image is None or self.source is None or fmt is None:
            return

        self._discard_converted()
        dest = self.workdir / f"{self.source.stem}{fmt.extension}"
        self.root.configure(cursor="watch")
        self.root.update_idletasks()
        try:
            convert(self.image, dest, fmt)
        except Exception as exc:
            dest.unlink(missing_ok=True)
            messagebox.showerror(
                "Conversion failed", f"Could not convert to {fmt.label}.\n\n{exc}", parent=self.root
            )
            self.status.configure(text="")
            return
        finally:
            self.root.configure(cursor="")

        self.converted = dest
        self.converted_format = fmt
        self.save_button.configure(state="normal")
        self.status.configure(
            text=f"Converted to {fmt.label} ({_format_size(dest.stat().st_size)}). "
            "Click Save… to keep a copy."
        )

    def _save(self) -> None:
        if self.converted is None or self.converted_format is None or self.source is None:
            return
        fmt = self.converted_format
        filename = filedialog.asksaveasfilename(
            parent=self.root,
            title="Save converted image",
            initialdir=self.source.parent,
            initialfile=self.converted.name,
            defaultextension=fmt.extension,
            filetypes=[(fmt.label, f"*{fmt.extension}"), ("All files", "*.*")],
        )
        if not filename:
            return
        try:
            shutil.copyfile(self.converted, filename)
        except OSError as exc:
            messagebox.showerror("Save failed", str(exc), parent=self.root)
            return
        self.status.configure(text=f"Saved {filename}")


def main() -> int:  # pragma: no cover - needs a display; not run in CI
    # The temporary directory holds converted files; it is removed when the app exits.
    with tempfile.TemporaryDirectory(prefix="imgconv-") as workdir:
        root = TkinterDnD.Tk()
        App(root, Path(workdir))
        root.mainloop()
    return 0
