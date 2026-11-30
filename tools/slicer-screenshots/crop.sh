#!/bin/sh
# Crop the full-screen captures (shot NAME on the guest) to the pages'
# screenshots, the key blacked out, as web/public/help/slicers has them.
# Run in the directory holding the captures; writes out/.
set -e
mkdir -p out
c() { # capture geometry [key-rectangle key-label-offset] name
	convert "$1.png" -crop "$2" +repage ${3:+-fill "#3a3f3a" -draw "rectangle $3" -fill white -pointsize 13 -annotate "$4" "(your key)"} -strip PNG8:"out/$5.png"
}
c p08 470x230+970+95 "" "" prusaslicer-1-add-physical-printer
c p13 800x535+320+184 "238,231 412,253" "+268+247" prusaslicer-2-octoprint-address-key
c p12 800x535+320+184 "" "" prusaslicer-3-test
c p16 470x60+970+840 "" "" prusaslicer-4-send-button
c p17 518x254+460+321 "" "" prusaslicer-5-upload
c o11 432x120+0+88 "" "" orcaslicer-1-connection
c o13 636x402+402+289 "238,230 368,253" "+260+246" orcaslicer-2-octo-klipper-address-key
c o12 636x402+402+289 "" "" orcaslicer-3-test
c o17 300x100+1140+38 "" "" orcaslicer-4-print
c o19 518x200+459+350 "" "" orcaslicer-5-upload
