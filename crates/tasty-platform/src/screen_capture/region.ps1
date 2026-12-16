$ErrorActionPreference = 'Stop'
Add-Type -ReferencedAssemblies System.Drawing,System.Windows.Forms -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Drawing.Drawing2D;
using System.Runtime.InteropServices;
using System.Windows.Forms;

// The worker starts a private STA. Never display the captured pixels in the clipboard or a temp file.
public sealed class RegionPicker : Form {
    [DllImport("user32.dll")]
    static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    readonly Bitmap picture;
    readonly string[] labels;
    readonly Color[] ink;
    readonly float[] dimensions;
    int band, pad, border, minimum, gap;
    int keyHeight, keyPad, radius, shadow;
    Font mono, body, keyFont;
    Rectangle source, target, picked, result;
    Point? anchor;
    Point tip;

    public static Rectangle Fit(Size area, Size image) {
        double scale = Math.Min(1, Math.Min((double)area.Width/image.Width, (double)area.Height/image.Height));
        int w = Math.Max(1, (int)Math.Round(image.Width*scale));
        int h = Math.Max(1, (int)Math.Round(image.Height*scale));
        return new Rectangle((area.Width-w)/2, (area.Height-h)/2, w,h);
    }
    static int Map(int value, int start, int length, int pixels) {
        double f = (value-start)/(double)length;
        return (int)Math.Round(Math.Max(0, Math.Min(1,f))*pixels);
    }
    public static Rectangle Crop(Rectangle box, Size image, Point a, Point b, int min) {
        int left = Math.Max(box.Left,Math.Min(a.X,b.X)), right = Math.Min(box.Right,Math.Max(a.X,b.X));
        int top = Math.Max(box.Top,Math.Min(a.Y,b.Y)), bottom = Math.Min(box.Bottom,Math.Max(a.Y,b.Y));
        if (right-left<min || bottom-top<min) return Rectangle.Empty;
        return Rectangle.FromLTRB(Map(left,box.Left,box.Width,image.Width), Map(top,box.Top,box.Height,image.Height),
            Map(right,box.Left,box.Width,image.Width),Map(bottom,box.Top,box.Height,image.Height));
    }

    RegionPicker(Bitmap image, string[] words, string[] colors, float[] dimensions) {
        picture = image;
        this.dimensions = dimensions;
        labels = words;
        ink = Array.ConvertAll(colors, ColorTranslator.FromHtml);
        ink[4] = Color.FromArgb((int)dimensions[12],ink[4]);
        ink[6] = Color.FromArgb((int)Math.Round(dimensions[6]*255),ink[6]);
        DoubleBuffered = true;
        ResizeRedraw = true;
        AutoScaleMode = AutoScaleMode.None;
        StartPosition = FormStartPosition.Manual;
        Bounds = Screen.FromPoint(Cursor.Position).WorkingArea;
        WindowState = FormWindowState.Maximized;
        BackColor = ink[0];
        Text = Application.ProductName;
        using (Graphics graphics = CreateGraphics()) ApplyDpi(graphics.DpiX);
    }
    public static int ToPixels(float value, float dpi) {
        return Math.Max(1,(int)Math.Round(value*dpi/96));
    }
    void ApplyDpi(float dpi) {
        int[] px = Array.ConvertAll(dimensions, v => ToPixels(v,dpi));
        band=px[0]; pad=px[1]; border=px[2]; minimum=px[3]; gap=px[4];
        keyHeight=px[7]; keyPad=px[8]; radius=px[10]; shadow=px[11];
        if (keyFont!=null) keyFont.Dispose();
        keyFont = new Font(FontFamily.GenericMonospace,px[9],GraphicsUnit.Pixel);
        if (body!=null) body.Dispose();
        if (mono!=null) mono.Dispose();
        body = new Font(SystemFonts.MessageBoxFont.FontFamily,px[5],GraphicsUnit.Pixel);
        mono = new Font(FontFamily.GenericMonospace,px[5],GraphicsUnit.Pixel);
        MinimumSize = new Size(band*9,band*6);
        ResetStage();
    }
    void ResetStage() {
        anchor=null;
        target=source=picked=Rectangle.Empty;
        if (Capture) Capture=false;
        Invalidate();
    }
    protected override void WndProc(ref Message msg) {
        const int WM_DPICHANGED = 0x02e0;
        if (msg.Msg==WM_DPICHANGED && dimensions!=null)
            ApplyDpi(msg.WParam.ToInt64() & 0xffff);
        base.WndProc(ref msg);
    }
    protected override void OnClientSizeChanged(EventArgs e) {
        base.OnClientSizeChanged(e);
        if (!target.IsEmpty) ResetStage();
    }
    protected override void OnMouseCaptureChanged(EventArgs e) {
        base.OnMouseCaptureChanged(e);
        if (!Capture && anchor.HasValue) ResetStage();
    }
    void UpdatePick(Point point) {
        tip = point;
        if (!anchor.HasValue) return;
        picked = Crop(target, picture.Size,anchor.Value,tip,minimum);
        source = Crop(target,target.Size,anchor.Value,tip,1);
        if (!source.IsEmpty) source.Offset(target.Location);
        Invalidate();
    }
    protected override void OnMouseDown(MouseEventArgs e) {
        if (DialogResult!=DialogResult.None || e.Button!=MouseButtons.Left || e.Y<band || target.IsEmpty) return;
        Capture=true;
        anchor=e.Location;
        UpdatePick(e.Location);
    }
    protected override void OnMouseMove(MouseEventArgs e) {
        Cursor = e.Y<band && !anchor.HasValue ? Cursors.Default : Cursors.Cross;
        UpdatePick(e.Location);
    }
    protected override void OnMouseUp(MouseEventArgs e) {
        if (!anchor.HasValue || e.Button!=MouseButtons.Left) return;
        UpdatePick(e.Location);
        anchor=null;
        result = picked;
        DialogResult = result.IsEmpty ? DialogResult.Cancel : DialogResult.OK;
    }
    protected override bool ProcessCmdKey(ref Message msg, Keys key) {
        if (key!=Keys.Escape) return base.ProcessCmdKey(ref msg,key);
        ResetStage();
        DialogResult=DialogResult.Cancel;
        return true;
    }
    void Keycap(Graphics g, Rectangle box, Color color) {
        int d=radius*2;
        using (var path=new GraphicsPath())
        using (var brush=new SolidBrush(color)) {
            path.AddArc(box.Left,box.Top,d,d,180,90);
            path.AddArc(box.Right-d,box.Top,d,d,270,90);
            path.AddArc(box.Right-d,box.Bottom-d,d,d,0,90);
            path.AddArc(box.Left,box.Bottom-d,d,d,90,90);
            path.CloseFigure();
            g.FillPath(brush,path);
        }
    }
    protected override void OnPaint(PaintEventArgs e) {
        int w=ClientSize.Width, h=ClientSize.Height;
        if (w<=pad*2 || h<=band+pad*2) return;
        Rectangle next=Fit(new Size(w-pad*2,h-band-pad*2),picture.Size);
        next.Offset(pad,band+pad);
        if (target!=next) {target=next; anchor=null; source=picked=Rectangle.Empty;}
        Graphics g=e.Graphics;
        using (var bg=new SolidBrush(ink[1])) g.FillRectangle(bg,0,0,w,band);
        using (var rule=new SolidBrush(ink[4])) g.FillRectangle(rule,0,band-border,w,border);
        using (var frame=new SolidBrush(ink[5])) g.FillRectangle(frame,Rectangle.Inflate(target,border,border));
        g.DrawImage(picture,target);
        bool drag=anchor.HasValue && !picked.IsEmpty;
        var save=g.Save();
        if (drag) g.ExcludeClip(source);
        using (var shade=new SolidBrush(ink[6])) g.FillRectangle(shade,target);
        if (drag) {
            using (var light=new SolidBrush(ink[7])) g.FillRectangle(light,Rectangle.Inflate(source,border*2,border*2));
            using (var dark=new SolidBrush(ink[8])) g.FillRectangle(dark,Rectangle.Inflate(source,border,border));
        }
        g.Restore(save);
        var flags=TextFormatFlags.SingleLine|TextFormatFlags.VerticalCenter|TextFormatFlags.NoPrefix|TextFormatFlags.NoPadding;
        int width=TextRenderer.MeasureText(g,labels[2],body,Size.Empty,flags).Width;
        int x=w-pad-width;
        TextRenderer.DrawText(g,labels[2],body,new Rectangle(x,0,width,band),ink[3],flags);
        width=Math.Max(keyHeight,TextRenderer.MeasureText(g,"Esc",keyFont,Size.Empty,flags).Width+2*keyPad);
        x-=pad+width;
        var key=new Rectangle(x,(band-keyHeight)/2,width,keyHeight);
        Keycap(g,key,ink[10]);
        key.Inflate(-border,-border);
        key.Height-=shadow;
        Keycap(g,key,ink[9]);
        TextRenderer.DrawText(g,"Esc",keyFont,key,ink[11],flags|TextFormatFlags.HorizontalCenter);
        x-=gap;
        if (drag) {
            string size=picked.Width+" \u00d7 "+picked.Height;
            width=TextRenderer.MeasureText(g,size,mono,Size.Empty,flags).Width;
            x-=width;
            TextRenderer.DrawText(g,size,mono,new Rectangle(x,0,width,band),ink[2],flags);
            x-=gap;
        }
        if(x>pad) TextRenderer.DrawText(g,labels[drag?1:0],body,new Rectangle(pad,0,x-pad,band),ink[2],flags|TextFormatFlags.EndEllipsis);
    }
    protected override void Dispose(bool disposing) {
        if(disposing && keyFont!=null) keyFont.Dispose();
        if(disposing && body!=null) body.Dispose();
        if(disposing && mono!=null) mono.Dispose();
        base.Dispose(disposing);
    }
    public static bool Run(string path, string[] words, string[] colors, float[] dimensions) {
        SetThreadDpiAwarenessContext(new IntPtr(-4));
        var bounds=SystemInformation.VirtualScreen;
        using(var image=new Bitmap(bounds.Width,bounds.Height,PixelFormat.Format32bppRgb)) {
            using(var g=Graphics.FromImage(image)) g.CopyFromScreen(bounds.Location,Point.Empty,bounds.Size);
            using(var form=new RegionPicker(image,words,colors,dimensions)) {
                if (form.ShowDialog()!=DialogResult.OK) return false;
                using(var crop=image.Clone(form.result,image.PixelFormat)) crop.Save(path,ImageFormat.Png);
                return true;
            }
        }
    }
}
'@
$style = $env:TASTY_CAPTURE_STYLE | ConvertFrom-Json
if (![RegionPicker]::Run($env:TASTY_CAPTURE_PATH, $style.words, $style.colors, $style.dimensions)) { exit 20 }
