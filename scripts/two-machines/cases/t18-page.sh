# The page in a browser on the copy, while the main server is off and after it is back
the_case() {
  two
  open_page copy
  step connected
  on main signal kanz TERM
  until_it_says 20 offline sync .state
  step offline
  step change
  is "how much is queued" "$(sync .queued)" 1
  # The main server is off, so nobody asks it.
  is "how often it is here" "$(on copy titled "From the page")" 1
  step look-offline
  serve_main
  until_it_says 60 yes is_level
  step look-back
  is "how often it is there and here" "$(on main titled "From the page") $(on copy titled "From the page")" "1 1"
  close_page
  the_same
  note "the pictures are in $folder/pictures/$run: somebody has to look at them"
}
