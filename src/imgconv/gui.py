"""Tkinter graphical interface."""

import tkinter as tk
from tkinter import ttk


class App(ttk.Frame):
    def __init__(self, master: tk.Tk) -> None:
        super().__init__(master, padding=24)
        master.title("imgconv")
        master.minsize(320, 120)
        self.grid(sticky="nsew")
        master.columnconfigure(0, weight=1)
        master.rowconfigure(0, weight=1)

        ttk.Label(self, text="Hello, world!").grid(row=0, column=0, pady=(0, 12))
        ttk.Button(self, text="Quit", command=master.destroy).grid(row=1, column=0)


def main() -> int:
    root = tk.Tk()
    App(root)
    root.mainloop()
    return 0
