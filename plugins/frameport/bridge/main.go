// A single authenticated camera session. Requests are serialized on stdin.
// Only the Rust parent chooses staging paths. Credentials never appear in argv.
package main

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/netip"
	"os"
	"path"
	"strings"
	"time"

	"github.com/knallli/alpha2go/discovery"
	"github.com/knallli/alpha2go/ptpip"
)

type request struct {
	IDs                                               []string
	Confirmed                                         bool
	Op, Host, User, Password, Fingerprint, ID, Target string
	Large                                             bool
}
type photo struct {
	Parent    uint32 `json:"parent,omitempty"`
	Group     uint32 `json:"group,omitempty"`
	Protected bool   `json:"protected,omitempty"`
	ID        string `json:"id"`
	Name      string `json:"name"`
	Taken     string `json:"taken"`
	Size      uint64 `json:"size"`
	content   uint32
	file      uint16
}
type session struct {
	client  *ptpip.Client
	device  *ptpip.DeviceInfo
	inCard  bool
	handles []uint32
	index   int
	tunnel  *ptpip.SSHDialer
	files   map[string]photo
	demo    *demo
}
type object map[string]any

const slot = 1
const dateLayout = "2006-01-02 15:04:05"

func (s *session) close() {
	if s.client != nil {
		ctx, cancel := context.WithTimeout(context.Background(), time.Second)
		defer cancel()
		_ = s.leaveCard(ctx)
		s.client.CloseSession(ctx)
		s.client.Close()
	}
	if s.tunnel != nil {
		s.tunnel.Close()
	}
	*s = session{}
}
func (s *session) connect(ctx context.Context, r request) (any, error) {
	ip, err := netip.ParseAddr(r.Host)
	if err != nil || !ip.Is4() || !(ip.IsPrivate() || ip.IsLinkLocalUnicast()) {
		return nil, errors.New("请输入相机的局域网 IPv4 地址")
	}
	if r.User == "" || r.Password == "" || r.Fingerprint == "" {
		return nil, errors.New("请填写相机的用户名、密码和指纹")
	}
	return s.dial(ctx, r, 0)
}
func (s *session) dial(ctx context.Context, r request, port int) (any, error) {
	s.tunnel = ptpip.NewSSHDialer(ptpip.SSHConfig{Port: port, User: r.User, Password: r.Password, Fingerprint: r.Fingerprint})
	opts := ptpip.Options{Name: "Frameport", DialContext: s.tunnel.DialContext, IOTimeout: 16 * time.Second}
	if os.Getenv("FRAMEPORT_TRACE") == "1" {
		opts.Trace = func(ev ptpip.TraceEvent) {
			fmt.Fprintf(os.Stderr, "PTP %04x %s %s %v\n", ev.Op, ev.Phase, ev.Dur, ev.Err)
		}
	}
	c, err := ptpip.Dial(ctx, r.Host, opts)
	if err != nil {
		return nil, fmt.Errorf("建立相机通道失败（%w）", err)
	}
	s.client = c
	di, err := c.GetDeviceInfo(ctx)
	if err != nil {
		return nil, fmt.Errorf("读取相机信息失败（%w）", err)
	}
	s.device = di
	if !di.IsSony() {
		return nil, errors.New("此设备不是索尼相机")
	}
	if err = c.OpenSession(ctx, 1); err != nil {
		return nil, fmt.Errorf("打开遥控会话失败（%w）", err)
	}
	if _, err = c.SonyHandshake(ctx); err != nil {
		return nil, fmt.Errorf("索尼遥控握手失败（%w）", err)
	}
	if os.Getenv("FRAMEPORT_TRACE") == "1" {
		fmt.Fprintf(os.Stderr, "model %s firmware %s single=%v remote=%v\n", di.Model, di.DeviceVersion, di.Supports(0x9251), di.SupportsSonyRemoteTransfer())
	}
	props, err := readProps(ctx, c)
	if err != nil {
		return nil, err
	}
	return object{"canDelete": s.canDelete(), "legacy": !di.SupportsSonyRemoteTransfer(), "small": props[ptpip.SonyPropTransferSize].Current.Int == ptpip.SonyTransferSmall, "model": di.Model, "firmware": di.DeviceVersion, "dual": props[ptpip.SonyPropStoreDestination].Current.Int == ptpip.SonyStoreHostAndCard}, nil
}

// Some ILCE-6700 firmware leaves a 0x9251 single-property read unanswered.
// Read the complete 0x9209 snapshot instead, including capture queue and destination.
func readProps(ctx context.Context, c *ptpip.Client) (ptpip.SonyProps, error) {
	values, err := c.SonyGetProps(ctx, false)
	if err != nil {
		return nil, fmt.Errorf("读取相机设置失败（%w）", err)
	}
	props := ptpip.SonyProps{}
	props.Update(values)
	if os.Getenv("FRAMEPORT_TRACE") == "1" {
		fmt.Fprintf(os.Stderr, "props=%d destination=%x queue=%x size=%d\n", len(props), props[0xd222].Current.Int, props[0xd215].Current.Int, props[0xd268].Current.Int)
	}
	return props, nil
}

func listed(contents []ptpip.SonyContent) []photo {
	out := []photo{}
	for _, ct := range contents {
		if ct.Dummy {
			continue
		}
		for _, f := range ct.Files {
			name := path.Base(strings.ReplaceAll(f.Path, "\\", "/"))
			if !photoName(name) {
				continue
			}
			id := fmt.Sprintf("%x-%x-%d-%d", ct.ID, f.ID, ct.CreatedUTC.UnixMilli(), f.Size)
			out = append(out, photo{ID: id, Name: name, Taken: ct.CreatedLocal.Format(dateLayout), Size: f.Size, content: ct.ID, file: f.ID, Group: ct.ID, Protected: ct.Protected})
		}
	}
	return out
}
func (s *session) run(ctx context.Context, r request) (any, error) {
	switch r.Op {
	case "discover":
		ips := discovery.SSDPSony(ctx, "239.255.255.250:1900", 2300*time.Millisecond)
		return append([]string{}, ips...), nil
	case "connect":
		return s.connect(ctx, r)
	case "demo":
		s.demo = newDemo()
		return object{"canDelete": true, "model": "α6700 · 演示", "firmware": "模拟数据", "dual": true}, nil
	}
	if s.demo != nil {
		return s.demo.run(r)
	}
	c := s.client
	if c == nil {
		return nil, errors.New("请先连接相机")
	}
	switch r.Op {
	case "delete":
		return s.deleteSelected(ctx, r)
	case "resume":
		return true, s.leaveCard(ctx)
	case "list", "more":
		if !s.device.SupportsSonyRemoteTransfer() {
			return s.cardPage(ctx, r.Op == "list")
		}
		rows, err := c.SonyListAllContents(ctx, slot)
		if err != nil {
			return nil, err
		}
		photos := listed(rows)
		s.files = map[string]photo{}
		for _, p := range photos {
			s.files[p.ID] = p
		}
		return photos, nil
	case "health":
		if s.inCard {
			_, err := c.GetStorageIDs(ctx)
			return err == nil, err
		}
		_, err := readProps(ctx, c)
		return err == nil, err
	case "pending":
		if s.inCard {
			return false, c.Err()
		}
		if s.device.Supports(ptpip.OpSonyGetExtDeviceProp) {
			ready, _, err := c.SonyCapturedPending(ctx)
			return ready, err
		}
		props, err := readProps(ctx, c)
		if err != nil {
			return nil, err
		}
		q, ok := props[ptpip.SonyPropCapturedImages]
		if !ok {
			return nil, errors.New("机身未提供拍摄队列状态")
		}
		return q.Current.Int&0x8000 != 0, nil
	case "capture":
		if s.inCard {
			return nil, errors.New("读卡期间不能接收新照片")
		}
		// Don't consume the host queue unless there should also be a copy on card.
		props, err := readProps(ctx, c)
		if err != nil {
			return nil, err
		}
		if props[ptpip.SonyPropStoreDestination].Current.Int != ptpip.SonyStoreHostAndCard {
			return nil, errors.New("请设为「目的地+拍摄装置」后重连")
		}
		return writePhoto(r.Target, func(f *os.File) (photo, int64, error) {
			info, n, err := c.SonyGetCapturedImage(ctx, f, nil)
			if err != nil {
				return photo{}, n, err
			}
			t, err := ptpip.ParseDate(info.CaptureDate, time.Local)
			if err != nil {
				t = time.Now()
			}
			name := path.Base(strings.ReplaceAll(info.Filename, "\\", "/"))
			size := uint64(info.CompressedSize)
			if size == 0 || size == 0xffffffff {
				size = uint64(n)
			}
			return photo{Name: name, Taken: t.Local().Format(dateLayout), Size: size}, n, nil
		})
	case "download", "thumb":
		p, ok := s.files[r.ID]
		if !ok {
			return nil, errors.New("照片列表已变化，请刷新")
		}
		if r.Op == "thumb" {
			var buf bytes.Buffer
			if s.inCard {
				if !s.device.Supports(ptpip.OpGetThumb) {
					return nil, errors.New("机身不支持缩略图")
				}
				_, err := c.Transaction(ctx, ptpip.OpGetThumb, []uint32{p.content}, nil, &buf)
				return thumbnailBytes(buf.Bytes()), err
			}
			kind := ptpip.SonyThumbnail
			if r.Large {
				kind = ptpip.SonyScreennail
			}
			_, err := c.SonyGetContentsCompressed(ctx, slot, p.content, p.file, kind, &buf)
			return thumbnailBytes(buf.Bytes()), err
		}
		return writePhoto(r.Target, func(f *os.File) (photo, int64, error) {
			if s.inCard {
				n, err := c.GetObject(ctx, p.content, f, nil)
				return p, n, err
			}
			n, err := c.SonyDownloadContentFile(ctx, slot, p.content, p.file, p.Size, f, nil)
			return p, n, err
		})
	}
	return nil, errors.New("不支持此操作")
}
func writePhoto(target string, write func(*os.File) (photo, int64, error)) (any, error) {
	f, err := os.OpenFile(target, os.O_WRONLY|os.O_TRUNC, 0600)
	if err != nil {
		return nil, err
	}
	p, n, err := write(f)
	closed := f.Close()
	if err != nil {
		return nil, err
	}
	if closed != nil {
		return nil, closed
	}
	if n <= 0 || uint64(n) != p.Size {
		return nil, errors.New("相机传输长度与文件大小不符，请从卡中重新下载")
	}
	return p, nil
}
func main() {
	s := session{}
	defer s.close()
	in := bufio.NewScanner(os.Stdin)
	out := json.NewEncoder(os.Stdout)
	for in.Scan() {
		var r request
		if json.Unmarshal(in.Bytes(), &r) != nil {
			return
		}
		timeout := 3 * time.Minute
		if r.Op == "connect" {
			timeout = 24 * time.Second
		}
		ctx, cancel := context.WithTimeout(context.Background(), timeout)
		data, err := s.run(ctx, r)
		cancel()
		response := object{"data": data}
		if err != nil {
			msg := err.Error()
			switch {
			case errors.Is(err, ptpip.ErrSSHAuth):
				msg = "相机拒绝登录，请检查用户名和密码"
			case errors.Is(err, ptpip.ErrCardUnavailable):
				msg = "相机暂时无法读卡，请退出回放或菜单后刷新"
			case errors.Is(err, ptpip.ErrSlotEmpty):
				msg = "未检测到可用的 SD 卡"
			case strings.Contains(msg, "fingerprint"):
				msg = "相机指纹不匹配，请核对机身显示的 SHA256 指纹。未发送密码。"
			}
			response = object{"error": msg}
		}
		if s.client != nil && s.client.Err() != nil {
			response["lost"] = true
		}
		if out.Encode(response) != nil {
			return
		}
	}
}
