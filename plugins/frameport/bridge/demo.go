package main

import (
	"bytes"
	"errors"
	"fmt"
	"image"
	"image/color"
	"image/jpeg"
	"math"
	"math/rand"
	"os"
	"time"
)

// Entirely local test camera. Generated JPEGs also exercise real file I/O.
type demo struct {
	photos  []photo
	data    map[string][]byte
	pending []photo
	counter int
}

func newDemo() *demo {
	d := &demo{data: map[string][]byte{}}
	for i := 0; i < 8; i++ {
		d.shot(time.Now().Add(time.Duration(i-9) * time.Minute))
	}
	return d
}
func (d *demo) shot(t time.Time) photo {
	d.counter++
	i := d.counter
	id := fmt.Sprintf("demo-%d", i)
	b := landscape(i, 960)
	p := photo{ID: id, Name: fmt.Sprintf("DEMO%04d.JPG", i), Taken: t.Format(dateLayout), Size: uint64(len(b))}
	d.photos = append(d.photos, p)
	d.data[id] = b
	return p
}
func (d *demo) run(r request) (any, error) {
	switch r.Op {
	case "delete":
		if !r.Confirmed || len(r.IDs) == 0 {
			return nil, errors.New("未确认删除")
		}
		reject := map[string]bool{}
		for _, id := range r.IDs {
			if d.data[id] == nil || reject[id] {
				return nil, errors.New("演示照片已变化")
			}
			reject[id] = true
		}
		keep := func(items []photo) []photo {
			out := []photo{}
			for _, p := range items {
				if !reject[p.ID] {
					out = append(out, p)
				}
			}
			return out
		}
		d.photos = keep(d.photos)
		d.pending = keep(d.pending)
		for id := range reject {
			delete(d.data, id)
		}
		return len(reject), nil
	case "list":
		return d.photos, nil
	case "simulate":
		d.pending = append(d.pending, d.shot(time.Now()))
		return true, nil
	case "pending":
		return len(d.pending) > 0, nil
	case "capture", "download", "thumb":
		var p photo
		if r.Op == "capture" {
			if len(d.pending) == 0 {
				return nil, errors.New("没有新照片")
			}
			p = d.pending[0]
			d.pending = d.pending[1:]
		} else {
			for _, v := range d.photos {
				if v.ID == r.ID {
					p = v
					break
				}
			}
		}
		data, ok := d.data[p.ID]
		if !ok {
			return nil, errors.New("照片不存在")
		}
		if r.Op == "thumb" {
			return data, nil
		}
		return writePhoto(r.Target, func(f *os.File) (photo, int64, error) {
			n, err := f.Write(data)
			return p, int64(n), err
		})
	}
	return nil, errors.New("无效的演示操作")
}
func landscape(seed, w int) []byte {
	pal := [][3]int{{0x28365d, 0xf4ac84, 0x142039}, {0x206776, 0xe1d9aa, 0x062e35}, {0x726c91, 0xffc8be, 0x342a46}, {0x913d2e, 0xffc765, 0x291928}, {0x08142f, 0x48648f, 0x030915}, {0x738b8a, 0xf4f6ef, 0x102928}, {0x445674, 0xf4c095, 0x16263d}, {0x8a5745, 0xffdea7, 0x452b2c}}
	p := pal[seed%len(pal)]
	rng := rand.New(rand.NewSource(int64(seed)))
	h := w * 2 / 3
	im := image.NewRGBA(image.Rect(0, 0, w, h))
	sx := 0.23 + rng.Float64()*.54
	sy := 0.22 + rng.Float64()*.21
	for x := 0; x < w; x++ {
		u := float64(x) / float64(w)
		var ridges [6]float64
		for j := range ridges {
			a := float64(j + seed*7)
			v := .44 + float64(j)*.094
			for k := 1.; k < 380; k *= 2.05 {
				v += .105 * math.Sin(u*k*5+23*a*k) / math.Pow(k, .82)
			}
			ridges[j] = v
		}
		for y := 0; y < h; y++ {
			v := float64(y) / float64(h)
			dist := math.Hypot((u-sx)*1.5, v-sy)
			a, b, r := p[0], p[1], math.Min(v*1.7, 1.)
			light := 40 * math.Exp(-dist*7)
			if dist < .066 {
				a = 0xfffbe4
				b = a
				light = 0
			}
			if seed%8 == 4 && rng.Float64() < .0008 {
				light += 170
			}
			for j, m := range ridges {
				if v >= m {
					a, b, r = p[1], p[2], .37+.125*float64(j)
					light = 14 * math.Min(1, (v-m)*7)
				}
			}
			light += rng.NormFloat64() * 2.9
			channel := func(n int) uint8 {
				return uint8(math.Max(0, math.Min(255, float64(a>>n&255)*(1-r)+float64(b>>n&255)*r+light)))
			}
			im.SetRGBA(x, y, color.RGBA{channel(16), channel(8), channel(0), 255})
		}
	}
	var b bytes.Buffer
	jpeg.Encode(&b, im, &jpeg.Options{Quality: 90})
	return b.Bytes()
}
