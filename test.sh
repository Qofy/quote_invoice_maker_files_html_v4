clear

cargo test  2>&1 \
  | sed --unbuffered -E  's@'"$HOME"'@@g' 2>&1  \
  | sed --unbuffered -E  's@'"$(pwd)"'@@g' 2>&1  \
  | sed --unbuffered -E  's@'"$HOME"'@@g'
