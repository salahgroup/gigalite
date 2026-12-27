import ctypes as C,ctypes.wintypes as W,tkinter as tk,sys,time
r=tk.Tk(); r.overrideredirect(True); r.geometry('8x8+0+0'); r.attributes('-topmost',True); r.update_idletasks()
u=C.WinDLL('user32'); h=u.GetAncestor(r.winfo_id(),2); u.SetWindowLongW(h,-20,u.GetWindowLongW(h,-20)|0x08000080)
C.windll.winmm.timeBeginPeriod(1); k=0
def t():
    global k; k=1-k; r.configure(bg='#101010' if k else '#181818'); r.after(5,t)
t(); r.mainloop()
